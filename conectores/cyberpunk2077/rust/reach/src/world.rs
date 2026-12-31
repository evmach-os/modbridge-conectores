//! A ligação com o jogo: a cada quadro, vê as mãos e as coisas em volta e diz ao jogo o que a mão quer.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::sync::{Mutex, Once, PoisonError};
use std::time::{Duration, Instant};

use mb_cyberpunk_call::{Arg, Inside, every_frame};
use mb_cyberpunk_hands::{
    act,
    body::{self, Body, Place},
};
use mb_cyberpunk_rtti::names::{cname, tweak_id};
use mb_gesture::wheel::Kind;
use mb_vr::coords::EngineAxes;
use mb_vr::hands::{HANDS, RUMBLE, WORLD, WorldView};
use mb_vr::math::{Pose, Vec3};
use mb_vr::{Hand, HandInput, InputState};

use crate::pick::{
    Decision, Grab, How, Near, Palm, Picker, Push, Settle, Target, Thing, Unload, What, decide,
    nearest, settle,
};
use crate::talk::{Choices, Press, Talk};
use crate::{boards, look};

/// De quanto em quanto tempo a lista de coisas em volta é refeita, e a verificação de mão ocupada.
const LIST_EVERY: Duration = Duration::from_millis(250);
/// O diálogo muda a resposta marcada a cada toque: precisa ser lido mais vezes.
const TALK_EVERY: Duration = Duration::from_millis(50);
/// Mão a menos disto (cosseno) da frente da cabeça aponta para as respostas: 60 graus.
const TOWARDS: f32 = 0.5;
/// Só responde a mão erguida até isto dos olhos (m): os braços soltos ou no colo não escolhem nada.
const CHEST: f32 = -0.45;
/// Dirigindo, só responde a mão aberta erguida até isto dos olhos (m): o volante e o guidão ficam mais baixos.
const RAISED: f32 = -0.02;
/// Mão parada no ouvido por este tempo atende.
const ANSWER: Duration = Duration::from_millis(250);
/// Até onde procurar, contado do jogador.
const AROUND: f64 = 5.0;
/// Até onde a outra mão conta como estando na mesma coisa.
const SAME: f32 = 0.7;
/// Ações de segurar pedem 0,3 s no jogo. Mais que o preciso é ruim: o mesmo botão, sem a oferta, abre a roda de armas.
const LONG: Duration = Duration::from_millis(450);
const SHORT: Duration = Duration::from_millis(120);
/// Lateral ou gatilho apertado, e solto.
const SQUEEZE: [f32; 2] = [0.6, 0.4];
/// Da empunhadura do controle até o meio da palma, no eixo para a frente.
const PALM_AHEAD: f32 = 0.03;
const HANDS_ORDER: [Hand; 2] = [Hand::Left, Hand::Right];

/// O que a parte dos botões precisa saber.
#[derive(Clone, Copy)]
pub struct Buttons {
    /// Que laterais agora servem para pegar, e não para o que eles fazem normalmente.
    pub claim: fn([bool; 2]),
    /// Que gatilhos agora só respondem ao diálogo: não atacam, não miram e não aceleram, até serem soltos.
    pub claim_triggers: fn([bool; 2]),
    /// Aperta o botão de usar do jogo por um instante.
    pub use_now: fn(),
    /// Aperta por este tempo o botão da primeira ação da coisa, ou o da segunda (`true`).
    pub press_use: fn(bool, Duration),
    /// O jogador passou a dirigir isto, ou parou de dirigir.
    pub driving: fn(Option<Kind>),
    /// Um toque no direcional: verdadeiro = para baixo.
    pub choose: fn(bool),
    /// Que mãos estão com o dedo numa tela: elas não pegam nada.
    pub touching: fn() -> [bool; 2],
}

static ENABLED: AtomicBool = AtomicBool::new(false);
static BUTTONS: Mutex<Option<Buttons>> = Mutex::new(None);
static TARGETS: AtomicU32 = AtomicU32::new(0);
static USES: AtomicU32 = AtomicU32::new(0);
static ANSWERED: AtomicU32 = AtomicU32::new(0);
static RINGING: AtomicBool = AtomicBool::new(false);
/// 0 = nada, [`ACCEPT`] ou [`REFUSE`].
static ASKED: AtomicU32 = AtomicU32::new(0);
const ACCEPT: u32 = 1;
const REFUSE: u32 = 2;
static REPLIES: AtomicU32 = AtomicU32::new(0);
static PUSHES: AtomicU32 = AtomicU32::new(0);
/// O último pedido, para o diagnóstico.
static STATE: Mutex<String> = Mutex::new(String::new());
static NEAR: Mutex<[Option<Near>; 2]> = Mutex::new([None; 2]);
static ERROR: Mutex<String> = Mutex::new(String::new());

/// As mãos passam a usar as coisas do mundo. Em erro nada muda no jogo; repetir não faz mal.
pub fn turn_on(buttons: Buttons) -> Result<(), String> {
    static ONCE: Once = Once::new();
    look::turn_on()?;
    mb_cyberpunk_call::turn_on()?;
    *BUTTONS.lock().unwrap_or_else(PoisonError::into_inner) = Some(buttons);
    ONCE.call_once(|| {
        let mut state = Reach::default();
        every_frame(move |inside| state.frame(inside));
    });
    ENABLED.store(true, SeqCst);
    Ok(())
}

/// Devolve o olhar e os botões ao jogo.
pub fn turn_off() -> Result<(), String> {
    ENABLED.store(false, SeqCst);
    if let Some(b) = *BUTTONS.lock().unwrap_or_else(PoisonError::into_inner) {
        (b.claim)([false; 2]);
        (b.claim_triggers)([false; 2]);
        (b.driving)(None);
    }
    look::turn_off()
}

/// Alguém está ligando para o jogador?
pub fn ringing() -> bool {
    RINGING.load(Relaxed)
}

/// Atende ou recusa quem está ligando, no próximo quadro do jogo. De qualquer thread.
pub fn answer(refuse: bool) {
    ASKED.store(if refuse { REFUSE } else { ACCEPT }, Relaxed);
}

/// O que está ao alcance de cada mão ([esquerda, direita]) agora, para ela se preparar antes de pegar. Só copia o que a thread
/// do jogo já sabe: pode ser chamada a cada quadro, de qualquer thread. Desligado, ou num veículo, não há nada.
pub fn near() -> [Option<Near>; 2] {
    *NEAR.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn summary() -> String {
    let error = ERROR.lock().unwrap_or_else(PoisonError::into_inner);
    let error = if error.is_empty() {
        String::new()
    } else {
        format!("; último problema: {error}")
    };
    format!(
        "mão no mundo: {} alvos, {} usos, {} ligações atendidas, {} respostas; {}{error}",
        TARGETS.load(Relaxed),
        USES.load(Relaxed),
        ANSWERED.load(Relaxed),
        REPLIES.load(Relaxed),
        look::summary()
    )
}

#[derive(Default)]
struct Reach {
    listed: Option<Instant>,
    things: Vec<Thing>,
    /// Tudo o que está em volta, também o que não dá para usar.
    around: Vec<(What, Vec3, bool)>,
    near: [Option<Near>; 2],
    /// A mão sem o andar do jogador, no quadro anterior, e a velocidade dela (m/s, eixos do mundo).
    grips: [Option<Vec3>; 2],
    moving: [Vec3; 2],
    pushes: [Push; 2],
    /// O jogador leva um corpo no ombro.
    carrying: bool,
    unload: Unload,
    /// A mão esquerda está no corpo carregado; e é para largá-lo agora.
    unloading: (bool, bool),
    /// Com algo na mão, ela não pega mais nada.
    busy: [bool; 2],
    body: Body,
    stepped: Option<Instant>,
    squeezed: [bool; 2],
    pulled: [bool; 2],
    picker: Picker,
    grab: Grab,
    /// A mão fechou nisto: falta o jogo dizer o que dá para fazer.
    taking: Option<(Target, Instant)>,
    /// Ela parou ali: não estava só passando.
    settled: bool,
    /// Quanto ela andou, contra a pessoa, desde que fechou.
    drift: Vec3,
    palms: [Option<Vec3>; 2],
    /// As palmas no quadro anterior e a velocidade delas no mundo, com o andar do jogador (m/s).
    passed: [Option<Vec3>; 2],
    passing: [Vec3; 2],
    /// Quanto durou o último quadro, em segundos.
    step: f32,
    shown: Option<(usize, u64)>,
    claimed: [bool; 2],
    /// Dedo numa tela.
    touching: [bool; 2],
    driving: Option<Kind>,
    asked: Option<Instant>,
    choices: Option<Choices>,
    talk: Talk,
    /// A mão está erguida para responder. Dirigindo, ela precisa ter subido aberta: não segura o volante.
    raised: [bool; 2],
    press: Option<Press>,
    ringing: bool,
    /// A mão no ouvido enquanto toca, e desde quando.
    ear: Option<(usize, Instant)>,
    answered: bool,
}

impl Reach {
    fn frame(&mut self, inside: &Inside) {
        let on = ENABLED.load(Acquire);
        self.press = None;
        let Some(buttons) = *BUTTONS.lock().unwrap_or_else(PoisonError::into_inner) else {
            return;
        };
        self.touching = (buttons.touching)();
        self.near = [None; 2];
        self.palms = [None; 2];
        self.unloading = (false, false);
        let target = on.then(|| self.look_around(inside)).flatten();
        *NEAR.lock().unwrap_or_else(PoisonError::into_inner) = self.near;
        let mut claim = self.touching.map(|t| t && on);
        if let Some((player, t)) = target {
            look::aim(player, t.thing.look());
            claim[t.hand] = true;
        } else {
            look::clear();
        }
        let ear = self.ear.map(|(hand, _)| hand);
        for hand in [self.talk.hand(), ear].into_iter().flatten().filter(|_| on) {
            claim[hand] = true;
        }
        claim[0] |= self.unloading.0 && on;
        if self.unloading.1 && on {
            (buttons.press_use)(false, LONG);
            RUMBLE.pulse(Hand::Left, 0.6, Duration::from_millis(50));
        }
        match self.press {
            Some(Press::Confirm) => {
                REPLIES.fetch_add(1, Relaxed);
                (buttons.use_now)();
            }
            Some(step) => (buttons.choose)(step == Press::Down),
            None => {}
        }
        // O lateral que pegou continua sendo "pegar" até soltar, mesmo que a coisa já tenha sumido.
        for (i, c) in claim.iter_mut().enumerate() {
            *c |= self.claimed[i] && self.squeezed[i];
        }
        // A cada quadro: ligar os controles de novo esquece o que foi pedido.
        if on {
            (buttons.claim)(claim);
            (buttons.claim_triggers)([0, 1].map(|h| self.talk.hand() == Some(h)));
            (buttons.driving)(self.driving);
        }
        self.claimed = claim;
        #[cfg(debug_assertions)]
        {
            *STATE.lock().unwrap_or_else(PoisonError::into_inner) = format!(
                "carregando={} empurrões={} tocando={} ouvido={ear:?} ocupadas={claim:?} dedo={:?} dirigindo={:?} confirmadas={} respostas={:?}\n{}perto={:?}",
                self.carrying,
                PUSHES.load(Relaxed),
                self.ringing,
                self.touching,
                self.driving,
                REPLIES.load(Relaxed),
                self.choices,
                format_args!(
                    "usos={} pegando={:?} ",
                    USES.load(Relaxed),
                    self.taking.map(|(t, _)| t.thing.id)
                ),
                self.near
            );
        }

        let now = target.map(|(_, t)| (t.hand, t.thing.id));
        if now != self.shown {
            self.shown = now;
            if let Some((hand, _)) = now {
                TARGETS.fetch_add(1, Relaxed);
                RUMBLE.pulse(HANDS_ORDER[hand], 0.25, Duration::from_millis(20));
            }
        }
        if let Some(t) = self.grab.step(self.squeezed, target.map(|(_, t)| t)) {
            self.taking = Some((t, Instant::now()));
            self.settled = t.thing.what != What::Person;
            self.drift = Vec3::ZERO;
        }
        self.take(inside, buttons, on, now);
    }

    /// A mão fechou numa coisa: aperta o botão do que o jogo oferece nela.
    fn take(&mut self, inside: &Inside, buttons: Buttons, on: bool, now: Option<(usize, u64)>) {
        let Some((t, since)) = self.taking.filter(|_| on) else {
            self.taking = None;
            return;
        };
        if !self.settled {
            let theirs = velocity(inside, t.thing.id).unwrap_or(Vec3::ZERO);
            let moving = self.passing[t.hand] - theirs;
            self.drift = self.drift + moving * self.step;
            let on_it = now == Some((t.hand, t.thing.id)) && self.squeezed[t.hand];
            match settle(since.elapsed(), on_it, moving.length(), self.drift.length()) {
                Settle::Wait => return,
                Settle::Drop => {
                    self.taking = None;
                    return;
                }
                Settle::Go => {
                    self.settled = true;
                    self.taking = Some((t, Instant::now()));
                }
            }
        }
        let since = self.taking.map_or(since, |(_, s)| s);
        let other = self.palms[1 - t.hand].is_some_and(|p| p.distance(t.thing.at) < SAME);
        let both = other && self.squeezed == [true; 2];
        let offers = boards::offers(inside).unwrap_or_else(|e| {
            *ERROR.lock().unwrap_or_else(PoisonError::into_inner) = e;
            Default::default()
        });
        match decide(since.elapsed(), offers, other, both) {
            Decision::Wait => return,
            Decision::GiveUp => {}
            Decision::Press { second, hold } => {
                USES.fetch_add(1, Relaxed);
                (buttons.press_use)(second, if hold { LONG } else { SHORT });
                let force = if t.how == How::Touch { 0.6 } else { 0.4 };
                RUMBLE.pulse(HANDS_ORDER[t.hand], force, Duration::from_millis(50));
            }
        }
        self.taking = None;
    }

    fn look_around(&mut self, inside: &Inside) -> Option<(u64, Target)> {
        let (view, input) = (WORLD.read()?, HANDS.read()?);
        for (hand, held) in input.hands.iter().zip(&mut self.squeezed) {
            *held = hand.squeeze > SQUEEZE[usize::from(*held)];
        }
        for (hand, held) in input.hands.iter().zip(&mut self.pulled) {
            *held = hand.trigger > SQUEEZE[usize::from(*held)];
        }
        let player = inside.player()?;
        let now = Instant::now();
        if self.listed.is_none_or(|t| now - t >= LIST_EVERY) {
            self.listed = Some(now);
            if let Err(e) = self.refresh(inside, player) {
                self.things.clear();
                self.around.clear();
                self.driving = None;
                *ERROR.lock().unwrap_or_else(PoisonError::into_inner) = e;
            }
        }
        self.near = [0, 1].map(|i| {
            let palm = palm(&view, &input.hands[i])?;
            self.palms[i] = Some(palm.at);
            nearest(palm.at, self.around.iter().copied())
        });
        let dt = self
            .stepped
            .replace(now)
            .map_or(Duration::ZERO, |t| now - t);
        self.step = dt.as_secs_f32();
        for i in 0..2 {
            let before = std::mem::replace(&mut self.passed[i], self.palms[i]);
            self.passing[i] = match (before, self.palms[i]) {
                (Some(a), Some(b)) if !dt.is_zero() => {
                    self.passing[i] * 0.5 + (b - a) * (0.5 / dt.as_secs_f32())
                }
                _ => Vec3::ZERO,
            };
        }
        self.push(inside, player, &view, &input, dt.as_secs_f32());
        if self.asked.is_none_or(|t| now - t >= TALK_EVERY) {
            self.asked = Some(now);
            self.choices = boards::choices(inside).unwrap_or_else(|e| {
                *ERROR.lock().unwrap_or_else(PoisonError::into_inner) = e;
                None
            });
        }
        let driving = self.driving.is_some();
        let least = view.head.position.y + if driving { RAISED } else { CHEST };
        for (i, raised) in self.raised.iter_mut().enumerate() {
            let grip = input.hands[i].grip;
            let high = grip.is_some_and(|g| g.pose.position.y > least);
            *raised = high && (!driving || *raised || !self.squeezed[i]);
        }
        let front = view.camera.rotation.rotate(Vec3::new(0.0, 1.0, 0.0));
        let pitch = [0, 1].map(|i| {
            if !self.raised[i] {
                return None;
            }
            let f = palm(&view, &input.hands[i])?.forward;
            (f.dot(front) > TOWARDS).then(|| f.z.clamp(-1.0, 1.0).asin().to_degrees())
        });
        self.press = self
            .talk
            .step(dt.as_secs_f32(), self.choices, pitch, self.pulled);
        // O botão que confirma também recarrega a arma: só vale se a lista ainda está lá, com a mesma resposta marcada.
        if self.press == Some(Press::Confirm) {
            let now = boards::choices(inside).unwrap_or_default();
            if now != self.choices {
                self.choices = now;
                self.press = None;
            }
        }
        // Conversando, a mão não pega nada.
        if self.talk.hand().is_some() {
            return None;
        }
        let torso = mb_vr::body::BODY.read().and_then(|b| b.yaw());
        self.body.step(view.head, torso, dt.as_secs_f32());
        let left = input.hands[0].grip;
        let left = left.map(|g| self.body.local(view.head, g.pose.position));
        self.unloading = self.unload.step(self.carrying, left, self.squeezed[0]);
        let fit = act::fit();
        let ear = |hand: &HandInput| {
            hand.grip.is_some_and(|g| {
                let at = self.body.local(view.head, g.pose.position);
                body::place(at, &fit, None) == Some(Place::Temple)
            })
        };
        // Quem já estava no ouvido fica até sair dali: a chamada acabou, mas a mão não quis abrir o scanner.
        let before = self.ear.map(|(hand, _)| hand);
        let hand = [0, 1]
            .into_iter()
            .find(|h| (self.ringing || before == Some(*h)) && ear(&input.hands[*h]));
        self.ear = hand.map(|h| {
            let since = self.ear.filter(|(before, _)| *before == h);
            (h, since.map_or(now, |(_, t)| t))
        });
        if !self.ringing {
            self.answered = false;
        } else if !self.answered
            && let Some(refuse) = match ASKED.load(Relaxed) {
                0 => (self.ear.is_some_and(|(_, t)| now - t >= ANSWER)).then_some(false),
                asked => Some(asked == REFUSE),
            }
        {
            self.answered = true;
            match boards::answer(inside, refuse) {
                Ok(()) => {
                    ANSWERED.fetch_add(1, Relaxed);
                }
                Err(e) => *ERROR.lock().unwrap_or_else(PoisonError::into_inner) = e,
            }
        }
        // Um pedido sem chamada não fica para a próxima.
        ASKED.store(0, Relaxed);
        // No coldre, a mão saca a arma: não pega o que estiver ao lado.
        let holster = |hand: &HandInput| {
            hand.grip.is_some_and(|g| {
                let at = self.body.local(view.head, g.pose.position);
                body::place(at, &fit, None).is_some()
            })
        };
        let palms = [0, 1].map(|i| {
            let hand = &input.hands[i];
            let free = !self.busy[i] && !self.touching[i] && !holster(hand);
            palm(&view, hand).filter(|_| free && !(i == 0 && self.unloading.0))
        });
        let target = self.picker.step(now, palms, &self.things)?;
        Some((player, target))
    }

    /// A mão aberta que chega rápido em alguém esbarra nele. A reação é a do jogo, a mesma de quando o jogador passa e encosta.
    fn push(
        &mut self,
        inside: &Inside,
        player: u64,
        view: &WorldView,
        input: &InputState,
        dt: f32,
    ) {
        for (i, side) in HANDS_ORDER.into_iter().enumerate() {
            let grip = input.hands[i].grip.map(|g| g.pose);
            let at = grip.map(|g| g.position);
            let before = std::mem::replace(&mut self.grips[i], at);
            let (Some(pose), Some(before), Some(palm)) = (grip, before, self.palms[i]) else {
                self.moving[i] = Vec3::ZERO;
                continue;
            };
            if dt <= 0.0 {
                continue;
            }
            let axes = axes();
            // Os dois lugares com a mesma vista: o andar do jogador fica de fora.
            let then = Pose {
                position: before,
                ..pose
            };
            let moved = view.place(pose, &axes).position - view.place(then, &axes).position;
            self.moving[i] = self.moving[i] * 0.5 + moved * (0.5 / dt);
            let open = !self.squeezed[i] && !self.busy[i] && !self.touching[i];
            let people = self.things.iter().filter(|t| t.what == What::Person);
            let near = |t: &&Thing| (t.at - palm).length();
            let Some(who) = people.min_by(|a, b| near(a).total_cmp(&near(b))) else {
                continue;
            };
            let (id, gap) = (who.id, who.at - palm);
            if self.pushes[i].step(Instant::now(), open, self.moving[i], gap) {
                match bump(inside, player, id, palm, self.moving[i]) {
                    Ok(true) => {
                        PUSHES.fetch_add(1, Relaxed);
                        RUMBLE.pulse(side, 0.7, Duration::from_millis(60));
                    }
                    Ok(false) => {}
                    Err(e) => *ERROR.lock().unwrap_or_else(PoisonError::into_inner) = e,
                }
            }
        }
    }

    fn refresh(&mut self, inside: &Inside, player: u64) -> Result<(), String> {
        self.things.clear();
        self.around.clear();
        self.driving = None;
        self.carrying = false;
        self.ringing = boards::ringing(inside)?;
        RINGING.store(self.ringing, Relaxed);
        let me = Arg::Object(player);
        let vehicle = inside.call_global("GetMountedVehicle;GameObject", &[me])?;
        if let Some(vehicle) = vehicle.value()?.object() {
            // No veículo, a mão só dirige.
            if inside
                .call(vehicle, "IsPlayerDriver", &[])?
                .value()?
                .is_true()
            {
                let bike = [Arg::Id(cname("vehicleBikeBaseObject"))];
                let bike = inside.call(vehicle, "IsA", &bike)?.value()?.is_true();
                self.driving = Some(if bike { Kind::Handlebar } else { Kind::Wheel });
            }
            return Ok(());
        }
        self.carrying = boards::carrying(inside, player)?;
        let items = inside.system("gameTransactionSystem")?;
        for (busy, slot) in self
            .busy
            .iter_mut()
            .zip(["AttachmentSlots.WeaponLeft", "AttachmentSlots.WeaponRight"])
        {
            let slot = Arg::Id(tweak_id(slot));
            let item = inside.call(items, "GetItemInSlot", &[me, slot])?.value()?;
            *busy = item.object().is_some();
        }

        each_part(inside, player, |part| {
            self.around.push((part.what, part.at, part.usable));
            // O que dá para fazer com alguém, vivo ou caído, o jogo só diz depois que o olhar vai para ele.
            let person = part.what == What::Person;
            if part.usable && !person || person && !self.carrying {
                self.things.push(Thing {
                    id: part.id,
                    at: part.at,
                    what: part.what,
                    tall: part.tall,
                });
            }
        })
    }
}

/// Um pedaço de uma coisa em volta.
struct Part {
    entity: u64,
    id: u64,
    at: Vec3,
    usable: bool,
    what: What,
    tall: bool,
}

fn each_part(inside: &Inside, player: u64, mut see: impl FnMut(Part)) -> Result<(), String> {
    let query = inside.structure(
        "TargetSearchQuery",
        &[
            ("testedSet", Arg::Text("Complete")),
            ("maxDistance", Arg::Float(AROUND)),
            ("ignoreInstigator", Arg::Bool(true)),
        ],
    )?;
    let targeting = inside.system("gametargetingTargetingSystem")?;
    let args = [Arg::Object(player), Arg::Held(&query)];
    let found = inside.call(targeting, "GetTargetParts", &args)?;
    let parts = found.outs.first().ok_or("sem a lista de alvos")?.items();
    let mut seen: Vec<(u64, bool, What, bool)> = Vec::new();
    for part in &parts {
        let part = [Arg::Held(part)];
        let part = inside.call_static("TS_TargetPartInfo", "GetComponent", &part)?;
        let Some(component) = part.value()?.object() else {
            continue;
        };
        let entity = inside.call(component, "GetEntity", &[])?.value()?;
        let Some(entity) = entity.object() else {
            continue;
        };
        let id = inside.call(entity, "GetEntityID", &[])?.value()?.id();
        let (usable, what, tall) = match seen.iter().find(|(i, ..)| *i == id) {
            Some((_, u, w, t)) => (*u, *w, *t),
            None => {
                let (u, w, t) = usable(inside, entity)?;
                seen.push((id, u, w, t));
                (u, w, t)
            }
        };
        // O componente fica onde se toca (o painel da máquina, a maçaneta); a coisa em si, na base dela.
        let world = inside.call(component, "GetLocalToWorld", &[])?.value()?;
        if let Some([x, y, z]) = world.floats().get(12..15) {
            see(Part {
                entity,
                id,
                at: Vec3::new(*x, *y, *z),
                usable,
                what,
                tall,
            });
        }
    }
    Ok(())
}

/// Avisa a pessoa de que alguém esbarrou nela. Falso = ela não está de pé para sentir.
fn bump(inside: &Inside, player: u64, id: u64, palm: Vec3, moving: Vec3) -> Result<bool, String> {
    let found = inside.call_static("ScriptGameInstance", "FindEntityByID", &[Arg::Id(id)])?;
    let person = found.value()?;
    let Some(who) = person.object() else {
        return Ok(false);
    };
    if inside.call(who, "IsIncapacitated", &[])?.value()?.is_true() {
        return Ok(false);
    }
    let vector = |object, name| -> Result<Vec3, String> {
        let v = inside.call(object, name, &[])?.value()?.floats();
        let [x, y, z, ..] = v[..] else {
            return Err("lugar que não dá para ler".into());
        };
        Ok(Vec3::new(x, y, z))
    };
    let give = |v: Vec3, w: f64| {
        let [x, y, z] = [v.x, v.y, v.z].map(|n| Arg::Float(n.into()));
        inside.structure(
            "Vector4",
            &[("X", x), ("Y", y), ("Z", z), ("W", Arg::Float(w))],
        )
    };
    let (at, front) = (
        vector(who, "GetWorldPosition")?,
        vector(who, "GetWorldForward")?,
    );
    let me = vector(player, "GetWorldPosition")?;
    let to = palm - at;
    let right = to.x * front.y - to.y * front.x > 0.0;
    let ahead = to.x * front.x + to.y * front.y > 0.0;
    let speed = moving.length();
    let (direction, from) = (give(moving * (1.0 / speed), 0.0)?, give(me, 1.0)?);
    let event = inside.create("gameinteractionsBumpEvent")?;
    let object = event.object().ok_or("sem o aviso de esbarrão")?;
    let away = me - at;
    for (name, value) in [
        ("side", Arg::Text(if right { "Right" } else { "Left" })),
        (
            "sourceLocation",
            Arg::Text(if ahead { "Front" } else { "Back" }),
        ),
        ("direction", Arg::Held(&direction)),
        ("sourcePosition", Arg::Held(&from)),
        ("sourceSquaredDistance", Arg::Float(away.dot(away).into())),
        ("sourceSpeed", Arg::Float(speed.min(4.0).into())),
        ("sourceRadius", Arg::Float(0.5)),
    ] {
        inside.set(object, name, &value)?;
    }
    inside.call(who, "QueueEvent", &[Arg::Held(&event)])?;
    Ok(true)
}

/// Para o console de desenvolvimento: as mãos e tudo o que elas poderiam pegar.
pub fn describe(inside: &Inside) -> Result<String, String> {
    use std::fmt::Write;
    let player = inside.player().ok_or("sem jogador")?;
    let mut text = String::new();
    let palms = match (WORLD.read(), HANDS.read()) {
        (Some(view), Some(input)) => [0, 1].map(|i| palm(&view, &input.hands[i])),
        _ => [None; 2],
    };
    let _ = writeln!(
        text,
        "{}",
        STATE.lock().unwrap_or_else(PoisonError::into_inner)
    );
    let mut parts = Vec::new();
    each_part(inside, player, |part| parts.push(part))?;
    for (name, palm) in ["esquerda", "direita"].iter().zip(&palms) {
        let _ = match palm {
            Some(p) => writeln!(text, "{name}: em {:?} para {:?}", p.at, p.forward),
            None => writeln!(text, "{name}: fora da vista"),
        };
    }
    for part in parts {
        let class = inside.call(part.entity, "GetClassName", &[])?.value()?;
        let away = palms.map(|p| p.map_or(f32::NAN, |p| p.at.distance(part.at)));
        let _ = writeln!(
            text,
            "{class:?} {:#x} {:?} usável={} em {:?}, a {away:.2?} m",
            part.id, part.what, part.usable, part.at
        );
    }
    Ok(text)
}

/// A velocidade de uma pessoa, em m/s. `None` = ela já não está ali.
fn velocity(inside: &Inside, id: u64) -> Option<Vec3> {
    let found = inside.call_static("ScriptGameInstance", "FindEntityByID", &[Arg::Id(id)]);
    let person = found.ok()?.value().ok()?;
    let v = inside.call(person.object()?, "GetVelocity", &[]).ok()?;
    let v = v.value().ok()?.floats();
    Some(Vec3::new(*v.first()?, *v.get(1)?, *v.get(2)?))
}

/// O jogo tem alguma ação para oferecer nesta coisa? O que ela é, e se é alta com o ponto no chão.
fn usable(inside: &Inside, entity: u64) -> Result<(bool, What, bool), String> {
    let is = |class| -> Result<bool, String> {
        let class = [Arg::Id(cname(class))];
        Ok(inside.call(entity, "IsA", &class)?.value()?.is_true())
    };
    for (class, what) in [
        ("gameItemDropObject", What::Item),
        ("gameItemObject", What::Item),
        ("gameLootContainerBase", What::Container),
    ] {
        if is(class)? {
            return Ok((true, what, false));
        }
    }
    if !is("gameObject")? {
        return Ok((false, What::Thing, false));
    }
    let mut what = What::Thing;
    for (class, w) in [
        ("gamePuppet", What::Person),
        ("Door", What::Door),
        ("Terminal", What::Screen),
        ("VendingMachine", What::Screen),
    ] {
        if is(class)? {
            what = w;
            break;
        }
    }
    let active = inside.call(entity, "HasAnyDirectInteractionActive", &[])?;
    let tall = what == What::Thing && (is("Stash")? || is("Wardrobe")?);
    Ok((active.value()?.is_true(), what, tall))
}

/// A palma no mundo do jogo. `None` = o headset não vê a mão.
fn palm(view: &WorldView, hand: &HandInput) -> Option<Palm> {
    let axes = axes();
    let ahead = Vec3::new(0.0, 1.0, 0.0);
    let grip = view.place(hand.grip?.pose, &axes);
    let forward = view.place(hand.aim?, &axes).rotation.rotate(ahead);
    Some(Palm {
        at: grip.position + forward * PALM_AHEAD,
        forward,
    })
}

/// Eixos do jogo: +X direita, +Z cima, +Y frente, em metros.
const fn axes() -> EngineAxes {
    EngineAxes::Z_UP
}

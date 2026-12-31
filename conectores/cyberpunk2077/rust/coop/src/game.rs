//! As mudanças no jogo, na thread dele. Cada objeto é procurado de novo a cada pedido.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::mem::ManuallyDrop;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use mb_cyberpunk_call::{Arg, Held, Inside};
use mb_cyberpunk_rtti::names::{cname, tweak_id};
use mb_shim::v1::ResultCode;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows_sys::Win32::UI::Input::XboxController::{
    XINPUT_GAMEPAD_X, XINPUT_STATE, XInputGetState,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use crate::loot::{self, Item};
use crate::motion::{At, Move, Reach, Step};
use crate::{Engine, Pressed, Refusal, Thing, Traits, lock};

const LIMIT: Duration = Duration::from_secs(2);
/// Quem pôs a proteção: só a nossa sai.
const OURS: &str = "modbridge";
/// O que sobra da vida (em %) de um personagem de missão que um amigo acertou.
const SPARED: f64 = 1.0;
/// A tecla de interagir do jogo. No controle é o X.
// TODO(fase-11, cyberpunk): a tecla que o jogador escolheu nas opções.
const INTERACT: i32 = b'F' as i32;
/// Perguntar ao Windows por um controle que não existe é lento.
const NO_PAD: Duration = Duration::from_secs(2);
/// Até onde o jogo procura coisas, a partir do jogador.
const THINGS_M: f64 = 64.0;
/// A parte dos baús e itens que mostra a opção de saquear.
const INTERACTION: [&str; 3] = ["interactions", "interaction", "Interaction"];
/// Tipos de `HUDActorType` em que cabem baús e itens soltos.
const GAME_OBJECT: i64 = 1;
const ITEM: i64 = 6;
/// Acima da cabeça.
const MARK_M: f64 = 2.1;

/// Por corpo e parte dele, o ponto que ela persegue.
type Targets = HashMap<(u64, usize), Option<Aim>>;

/// O ponto e o evento que prendeu a parte do corpo a ele.
struct Aim {
    target: Held,
    event: Held,
}

/// O jogo de verdade.
#[derive(Default)]
pub struct Cyberpunk {
    /// Corpos de amigos, e com quem cada um já está em paz.
    friends: Mutex<HashMap<u64, HashSet<u64>>>,
    /// As marcas com os nomes: por corpo, a do jogo.
    marks: Mutex<HashMap<u64, u64>>,
    /// O aviso na tela.
    line: Mutex<Option<u64>>,
    /// Quando perguntar de novo por cada controle.
    pads: Mutex<[Option<Instant>; 4]>,
    /// Os controles do headset.
    vr: Option<fn() -> Pressed>,
}

impl Cyberpunk {
    /// `vr` diz o que está apertado nos controles do headset.
    pub fn new(vr: fn() -> Pressed) -> Self {
        Cyberpunk {
            vr: Some(vr),
            ..Cyberpunk::default()
        }
    }

    fn pad(&self) -> bool {
        let mut pads = lock(&self.pads);
        let mut pressed = false;
        for (i, absent) in (0..).zip(pads.iter_mut()) {
            if absent.is_some_and(|until| Instant::now() < until) {
                continue;
            }
            let mut state = XINPUT_STATE::default();
            // SAFETY: só escreve em `state`.
            let found = unsafe { XInputGetState(i, &raw mut state) } == 0;
            *absent = (!found).then(|| Instant::now() + NO_PAD);
            pressed |= found && state.Gamepad.wButtons & XINPUT_GAMEPAD_X != 0;
        }
        pressed
    }
}

/// O número da fala com o nome deste corpo.
fn overhead(entity: u64) -> u64 {
    cname(&format!("modbridge-coop-nome-{entity:x}"))
}

fn broken(why: String) -> Refusal {
    (ResultCode::Error, why)
}

fn unavailable(why: &str) -> Refusal {
    (ResultCode::Unavailable, why.into())
}

fn gone() -> Refusal {
    (
        ResultCode::NotFound,
        "essa entidade não está por perto".into(),
    )
}

fn inside<T: Send + 'static>(
    job: impl FnOnce(&Scene) -> Result<T, Refusal> + Send + 'static,
) -> Result<T, Refusal> {
    let run = mb_cyberpunk_call::run(LIMIT, move |g: &Inside| {
        let player = g.player().filter(|_| g.game().instance().is_some());
        let player = player.ok_or_else(|| unavailable("nenhuma partida em andamento"))?;
        job(&Scene { g, player })
    });
    run.unwrap_or_else(|why| Err(unavailable(&why)))
}

struct Scene<'a> {
    g: &'a Inside,
    player: u64,
}

impl Scene<'_> {
    fn call(&self, object: u64, name: &str, args: &[Arg]) -> Result<(), Refusal> {
        self.g.call(object, name, args).map(|_| ()).map_err(broken)
    }

    fn ask(&self, object: u64, name: &str, args: &[Arg]) -> Result<Held, Refusal> {
        let reply = self.g.call(object, name, args);
        reply.and_then(|r| r.value()).map_err(broken)
    }

    fn yes(&self, object: u64, name: &str) -> Result<bool, Refusal> {
        Ok(self.ask(object, name, &[])?.is_true())
    }

    fn system(&self, class: &str) -> Result<u64, Refusal> {
        self.g.system(class).map_err(broken)
    }

    /// A entidade viva com este id; 0 = o jogador.
    fn find(&self, id: u64) -> Result<Held, Refusal> {
        if id == 0 {
            return self.g.hold(self.player).map_err(broken);
        }
        let args = [Arg::Id(id)];
        let found = self
            .g
            .call_static("ScriptGameInstance", "FindEntityByID", &args);
        let held = found.and_then(|r| r.value()).map_err(broken)?;
        match held.object() {
            Some(o) if self.yes(o, "IsAttached")? => Ok(held),
            _ => Err(gone()),
        }
    }

    /// O mesmo, só para personagens.
    fn puppet(&self, id: u64) -> Result<(Held, u64), Refusal> {
        let held = self.find(id)?;
        let object = held.object().ok_or_else(gone)?;
        let class = [Arg::Id(cname("ScriptedPuppet"))];
        if self.ask(object, "IsA", &class)?.is_true() {
            Ok((held, object))
        } else {
            Err((
                ResultCode::InvalidArgument,
                "isto não é um personagem".into(),
            ))
        }
    }

    fn id_of(&self, object: u64) -> Result<u64, Refusal> {
        Ok(self.ask(object, "GetEntityID", &[])?.id())
    }

    fn structure(&self, class: &str, fields: &[(&str, Arg)]) -> Result<Held, Refusal> {
        self.g.structure(class, fields).map_err(broken)
    }

    fn create(&self, class: &str, fields: &[(&str, Arg)]) -> Result<Held, Refusal> {
        let held = self.g.create(class).map_err(broken)?;
        let at = held.object();
        let at = at.ok_or_else(|| broken(format!("{class} não foi criado")))?;
        for (name, value) in fields {
            self.g.set(at, name, value).map_err(broken)?;
        }
        Ok(held)
    }

    // ---- vida

    /// Vida de agora, em %, e o máximo em pontos.
    fn health(&self, id: u64) -> Result<(f64, f64), Refusal> {
        let (system, who) = self.pools(id)?;
        let percent = [Arg::Held(&who), Arg::Text("Health"), Arg::Bool(true)];
        let now = self.ask(system, "GetStatPoolValue", &percent)?.float();
        let args = [Arg::Held(&who), Arg::Text("Health")];
        let max = self.ask(system, "GetStatPoolMaxPointValue", &args)?.float();
        if (0.0..=100.5).contains(&now) && max > 0.0 {
            Ok((now, max))
        } else {
            Err(unavailable("a vida ainda não está pronta"))
        }
    }

    fn points(&self, id: u64) -> Result<(f64, f64), Refusal> {
        let (percent, max) = self.health(id)?;
        Ok((percent / 100.0 * max, max))
    }

    fn set_health(&self, id: u64, percent: f64) -> Result<(), Refusal> {
        let (system, who) = self.pools(id)?;
        let args = [
            Arg::Held(&who),
            Arg::Text("Health"),
            Arg::Float(percent.clamp(0.0, 100.0)),
            Arg::Object(0),
            Arg::Bool(true), // em %
            Arg::Bool(false),
        ];
        self.call(system, "RequestSettingStatPoolValue", &args)
    }

    fn pools(&self, id: u64) -> Result<(u64, Held), Refusal> {
        let held = self.find(id)?;
        let id = self.id_of(held.object().ok_or_else(gone)?)?;
        let fields = [
            ("entityHash", Arg::Id(id)),
            ("idType", Arg::Text("EntityID")),
        ];
        let who = self.structure("gameStatsObjectID", &fields)?;
        Ok((self.system("gameStatPoolsSystem")?, who))
    }

    fn immortal(&self, id: u64, on: bool) -> Result<(), Refusal> {
        let held = self.find(id)?;
        let id = self.id_of(held.object().ok_or_else(gone)?)?;
        let system = self.system("gameGodModeSystem")?;
        let name = if on { "AddGodMode" } else { "RemoveGodMode" };
        let args = [Arg::Id(id), Arg::Text("Immortal"), Arg::Text(OURS)];
        self.call(system, name, &args)
    }

    fn kill(&self, id: u64) -> Result<(), Refusal> {
        let (_held, object) = self.puppet(id)?;
        if self.yes(object, "IsDead")? {
            return Ok(());
        }
        if self.yes(object, "IsQuest")? {
            return Err(unavailable("a morte deste personagem avançaria uma missão"));
        }
        self.immortal(id, false)?;
        self.call(object, "DisableKillReward", &[Arg::Bool(true)])?;
        self.call(object, "Kill", &[])
    }

    // ---- saque

    fn items(&self, object: u64) -> Result<Vec<Item>, Refusal> {
        let system = self.system("gameTransactionSystem")?;
        let all = self.g.call(system, "GetItemList", &[Arg::Object(object)]);
        let all = all.map_err(broken)?;
        let mut items = Vec::new();
        for data in all.outs.first().map(Held::items).unwrap_or_default() {
            let Some(data) = data.object() else { continue };
            let kind = self.ask(data, "GetItemType", &[])?;
            let kind = self.g.enum_name(&kind).unwrap_or_default();
            let tag = |name| self.ask(data, "HasTag", &[Arg::Text(name)]);
            if !loot::is_loot(&kind, tag("HideInUI")?.is_true()) {
                continue;
            }
            items.push(Item {
                record: self.ask(data, "GetID", &[])?.id() & 0xFF_FFFF_FFFF,
                name: self
                    .ask(data, "GetNameAsString", &[])?
                    .text()
                    .unwrap_or_default(),
                count: self.ask(data, "GetQuantity", &[])?.int() as i32,
                quest: tag("Quest")?.is_true(),
            });
        }
        Ok(items)
    }

    fn is(&self, object: u64, class: &str) -> Result<bool, Refusal> {
        Ok(self.ask(object, "IsA", &[Arg::Id(cname(class))])?.is_true())
    }

    /// Este objeto, se for um baú ou um item solto que se pode pegar.
    fn thing(&self, object: u64, id: u64) -> Result<Option<Thing>, Refusal> {
        let item = self.is(object, "gameItemDropObject")?;
        if !item && !self.is(object, "gameLootContainerBase")? {
            return Ok(None);
        }
        if !item && self.yes(object, "IsDisabled")? {
            return Ok(None);
        }
        let dynamic = self
            .g
            .call_static("entEntityID", "IsDynamic", &[Arg::Id(id)]);
        let at = self.ask(object, "GetWorldPosition", &[])?.floats();
        let [x, y, z] = std::array::from_fn(|i| at.get(i).copied().map_or(0.0, f64::from));
        let name = self.ask(object, "GetDisplayName", &[])?;
        let locked = if item {
            false
        } else {
            let state = self.ask(object, "GetPS", &[])?;
            match state.object() {
                Some(state) => self.yes(state, "IsLocked")?,
                None => false,
            }
        };
        Ok(Some(Thing {
            id,
            item,
            name: name.text().unwrap_or_default(),
            at: [x, y, z],
            quest: self.yes(object, "IsQuest")?,
            owned: !item && self.yes(object, "IsIllegal")?,
            empty: self.yes(object, "IsEmpty")?,
            locked,
            dynamic: dynamic.and_then(|r| r.value()).map_err(broken)?.is_true(),
        }))
    }

    /// Os baús e itens soltos até `radius` metros. A mira só vê 128 alvos; a lista do visor tem tudo o que está carregado.
    fn things(&self, radius: f64) -> Result<Vec<Thing>, Refusal> {
        let systems = self.system("gameScriptableSystemsContainer")?;
        let hud = self.ask(systems, "Get", &[Arg::Id(cname("HUDManager"))])?;
        let Some(hud) = hud.object() else {
            return Ok(Vec::new());
        };
        let here = self.ask(self.player, "GetWorldPosition", &[])?.floats();
        let mut all = Vec::new();
        for actor in self.ask(hud, "GetAllActors", &[])?.items() {
            let Some(actor) = actor.object() else {
                continue;
            };
            let kind = self.g.get(actor, "type").map_err(broken)?;
            if !matches!(kind.int(), GAME_OBJECT | ITEM) {
                continue;
            }
            let id = self.g.get(actor, "entityID").map_err(broken)?.id();
            let Ok(held) = self.find(id) else { continue };
            let Some(object) = held.object() else {
                continue;
            };
            if let Some(thing) = self.thing(object, id)? {
                let far = here.iter().zip(thing.at).take(3);
                let far = far.map(|(a, b)| (f64::from(*a) - b).powi(2)).sum::<f64>();
                if far <= radius * radius {
                    all.push(thing);
                }
            }
        }
        Ok(all)
    }

    /// Mostra ou esconde a opção de saquear de um baú. Só a parte que a mostra: a tranca dele ficaria no save.
    fn offer_container(&self, object: u64, on: bool) -> Result<(), Refusal> {
        for name in INTERACTION {
            let part = [Arg::Id(cname(name))];
            let part = self.ask(object, "FindComponentByName", &part)?;
            if let Some(part) = part.object() {
                return self.call(part, "Toggle", &[Arg::Bool(on)]);
            }
        }
        Err(unavailable("não achei onde este baú mostra o saque"))
    }

    // ---- tela

    /// Um quadro do jogo e a definição dele.
    fn board(&self, definition: &str) -> Result<(Held, Held), Refusal> {
        let all = self.g.call_global("GetAllBlackboardDefs", &[]);
        let all = all.and_then(|r| r.value()).map_err(broken)?;
        let missing = || broken(format!("o jogo não tem o quadro {definition}"));
        let definition = self
            .g
            .get(all.object().ok_or_else(missing)?, definition)
            .map_err(broken)?;
        let system = self.system("gameBlackboardSystem")?;
        let board = self.ask(system, "Get", &[Arg::Held(&definition)])?;
        Ok((board, definition))
    }

    /// Escreve no quadro que a legenda do jogo lê.
    fn subtitle(&self, field: &str, of: &str, item: &Arg) -> Result<(), Refusal> {
        let lines = self.g.list(of, std::slice::from_ref(item));
        let lines = lines.and_then(|l| self.g.variant(&l)).map_err(broken)?;
        let (board, definition) = self.board("UIGameData")?;
        let field = self.g.get(definition.object().ok_or_else(gone)?, field);
        let field = field.map_err(broken)?;
        let args = [Arg::Held(&field), Arg::Held(&lines), Arg::Bool(true)];
        self.call(board.object().ok_or_else(gone)?, "SetVariant", &args)
    }

    /// Uma fala na tela. De `body`, o texto fica em cima da cabeça dele até ser tirado.
    fn line(&self, id: u64, text: &str, body: Option<&Held>) -> Result<(), Refusal> {
        let me = self.g.hold(self.player).map_err(broken)?;
        let (kind, who) = match body {
            Some(_) => ("OverHeadAlwaysVisible", text),
            None => ("Regular", "ModBridge"),
        };
        let fields = [
            ("id", Arg::Id(id)),
            ("text", Arg::Text(text)),
            ("type", Arg::Text(kind)),
            ("speaker", Arg::Held(body.unwrap_or(&me))),
            ("speakerName", Arg::Text(who)),
            ("duration", Arg::Float(30.0)),
            ("isPersistent", Arg::Bool(body.is_some())),
        ];
        let line = self.structure("scnDialogLineData", &fields)?;
        self.subtitle("ShowDialogLine", "scnDialogLineData", &Arg::Held(&line))
    }

    /// O nome em cima da cabeça, e uma marca do mapa que segue o corpo, também atrás das paredes.
    fn mark(&self, entity: u64, name: &str) -> Result<u64, Refusal> {
        let (held, _) = self.puppet(entity)?;
        let data = [
            (
                "mappinType",
                Arg::Id(tweak_id("Mappins.DefaultStaticMappin")),
            ),
            ("variant", Arg::Text("CustomPositionVariant")),
            ("active", Arg::Bool(true)),
            ("visibleThroughWalls", Arg::Bool(true)),
        ];
        let data = self.structure("gamemappinsMappinData", &data)?;
        let up = [
            ("X", Arg::Float(0.0)),
            ("Y", Arg::Float(0.0)),
            ("Z", Arg::Float(MARK_M)),
        ];
        let up = self.structure("Vector3", &up)?;
        let system = self.system("gamemappinsMappinSystem")?;
        let args = [
            Arg::Held(&data),
            Arg::Held(&held),
            Arg::Id(0),
            Arg::Held(&up),
        ];
        let mark = self.ask(system, "RegisterMappinWithObject", &args)?;
        self.line(overhead(entity), name, Some(&held))?;
        Ok(self.g.field(&mark, "value").map_err(broken)?.int() as u64)
    }

    fn unmark(&self, entity: u64, mark: u64) -> Result<(), Refusal> {
        self.subtitle("HideDialogLine", "CRUID", &Arg::Id(overhead(entity)))?;
        let system = self.system("gamemappinsMappinSystem")?;
        let mark = self.structure("gameNewMappinID", &[("value", Arg::Int(mark as i64))])?;
        self.call(system, "UnregisterMappin", &[Arg::Held(&mark)])
    }

    // ---- movimento

    fn fixed(&self, at: At) -> Result<Held, Refusal> {
        let point = |v: f64| {
            let bits = Arg::Int((v * 131_072.0).round() as i64);
            self.structure("FixedPoint", &[("Bits", bits)])
        };
        let [x, y, z] = at.map(point);
        let (x, y, z) = (x?, y?, z?);
        let fields = [
            ("x", Arg::Held(&x)),
            ("y", Arg::Held(&y)),
            ("z", Arg::Held(&z)),
        ];
        self.structure("WorldPosition", &fields)
    }

    fn vector(&self, [x, y, z]: At) -> Result<Held, Refusal> {
        let [x, y, z, w] = [x, y, z, 1.0].map(Arg::Float);
        self.structure("Vector4", &[("X", x), ("Y", y), ("Z", z), ("W", w)])
    }

    /// Só a função do jogo marca que o destino é um ponto do mapa (ver o `mb-cyberpunk-act`).
    fn place(&self, at: At) -> Result<Held, Refusal> {
        let at = self.fixed(at)?;
        let empty = self.structure("AIPositionSpec", &[])?;
        let args = [Arg::Held(&empty), Arg::Held(&at)];
        let set = self
            .g
            .call_static("AIPositionSpec", "SetWorldPosition", &args);
        let place = set.map_err(broken)?.references.pop();
        place.ok_or_else(|| broken("o destino não foi criado".into()))
    }

    fn step(&self, id: u64, step: Step) -> Result<(), Refusal> {
        if step == Step::Stay {
            return Ok(());
        }
        let (_held, object) = self.puppet(id)?;
        let mind = self.ask(object, "GetAIControllerComponent", &[])?;
        let mind = mind.object().ok_or_else(gone)?;
        let all = [
            Arg::Id(cname("AIMoveCommand")),
            Arg::Bool(true),
            Arg::Bool(false),
        ];
        self.call(mind, "CancelOrInterruptCommand", &all)?;
        let command = match step {
            Step::Stay => return Ok(()),
            Step::Walk { to, gait } => {
                let to = self.place(to)?;
                let fields = [
                    ("movementTarget", Arg::Held(&to)),
                    ("movementType", Arg::Text(gait)),
                    ("desiredDistanceFromTarget", Arg::Float(0.1)),
                    ("finishWhenDestinationReached", Arg::Bool(true)),
                    ("ignoreNavigation", Arg::Bool(false)),
                    ("ignoreInCombat", Arg::Bool(false)),
                ];
                self.create("AIMoveToCommand", &fields)?
            }
            Step::Teleport { to, yaw } => {
                let to = self.vector(to)?;
                let fields = [
                    ("position", Arg::Held(&to)),
                    // O jogo conta no outro sentido.
                    ("rotation", Arg::Float(-f64::from(yaw))),
                    ("doNavTest", Arg::Bool(false)),
                ];
                self.create("AITeleportCommand", &fields)?
            }
        };
        let sent = self.ask(mind, "SendCommand", &[Arg::Held(&command)])?;
        sent.is_true()
            .then_some(())
            .ok_or_else(|| unavailable("o corpo não aceitou a ordem de andar"))
    }

    /// Prende uma parte do corpo a um ponto que se move com `SetWorldOffset`.
    fn aim(&self, object: u64, class: &str, part: &str) -> Result<Aim, Refusal> {
        let zero = self.fixed([0.0; 3])?;
        let args = [Arg::Held(&zero)];
        let made = self.g.call_static(
            "entIPositionProvider",
            "CreateStaticPositionProvider",
            &args,
        );
        let target = made.and_then(|r| r.value()).map_err(broken)?;
        let event = self.create(class, &[("bodyPart", Arg::Text(part))])?;
        let at = event.object().ok_or_else(gone)?;
        if class == "entIKTargetAddEvent" {
            // Só o lugar do punho: com o giro, o cotovelo pode quebrar.
            let request = [
                ("weightPosition", Arg::Float(1.0)),
                ("weightOrientation", Arg::Float(0.0)),
                ("transitionIn", Arg::Float(0.2)),
                ("transitionOut", Arg::Float(0.2)),
            ];
            let request = self.structure("animIKTargetRequest", &request)?;
            self.g
                .set(at, "request", &Arg::Held(&request))
                .map_err(broken)?;
        }
        self.call(at, "SetPositionProvider", &[Arg::Held(&target)])?;
        self.call(object, "QueueEvent", &[Arg::Held(&event)])?;
        Ok(Aim { target, event })
    }

    fn let_go(&self, object: u64, aim: &Aim, part: usize) -> Result<(), Refusal> {
        let (class, from, to) = match part {
            0 => ("entLookAtRemoveEvent", "outLookAtRef", "lookAtRef"),
            _ => ("entIKTargetRemoveEvent", "outIKTargetRef", "ikTargetRef"),
        };
        let added = aim.event.object().ok_or_else(gone)?;
        let link = self.g.get(added, from).map_err(broken)?;
        let event = self.create(class, &[(to, Arg::Held(&link))])?;
        self.call(object, "QueueEvent", &[Arg::Held(&event)])
    }

    fn reach(&self, id: u64, reach: &Reach) -> Result<(), Refusal> {
        thread_local! {
            /// Os pontos de cada corpo: cabeça, mão esquerda e mão direita. `None` = o jogo não aceitou, e não se tenta de novo.
            /// Nunca solto no fim da thread: aí o jogo já se desfez.
            static TARGETS: RefCell<ManuallyDrop<Targets>> = RefCell::default();
        }
        const PARTS: [(&str, &str); 3] = [
            ("entLookAtAddEvent", "Head"),
            ("entIKTargetAddEvent", "ikLeftArm"),
            ("entIKTargetAddEvent", "ikRightArm"),
        ];
        let goals = [reach.gaze, reach.left, reach.right];
        TARGETS.with_borrow_mut(|targets| {
            for (i, ((class, part), goal)) in PARTS.iter().zip(goals).enumerate() {
                let Some(goal) = goal else {
                    if let Some(aim) = targets.remove(&(id, i)).flatten() {
                        self.let_go(self.puppet(id)?.1, &aim, i)?;
                    }
                    continue;
                };
                if !targets.contains_key(&(id, i)) {
                    if targets.len() > 64 {
                        targets.clear(); // de corpos que já se foram
                    }
                    let (_held, object) = self.puppet(id)?;
                    let made = self.aim(object, class, part);
                    if let Err((_, why)) = &made {
                        tracing::warn!("co-op: o corpo não vai mexer {part}: {why}");
                    }
                    targets.insert((id, i), made.ok());
                }
                let target = targets.get(&(id, i)).and_then(Option::as_ref);
                if let Some(target) = target.and_then(|a| a.target.object()) {
                    let to = self.vector(goal)?;
                    self.call(target, "SetWorldOffset", &[Arg::Held(&to)])?;
                }
            }
            Ok(())
        })
    }

    // ---- paz

    /// O corpo de um amigo não se assusta nem foge: um morador correria do primeiro tiro.
    fn steady(&self, object: u64) -> Result<(), Refusal> {
        let part = self.ask(object, "GetStimReactionComponent", &[])?;
        let Some(part) = part.object() else {
            return Ok(());
        };
        self.call(part, "MapReactionPreset", &[Arg::Text("NoReaction")])?;
        self.call(part, "Toggle", &[Arg::Bool(false)])
    }

    fn attitude(&self, from: u64, to: u64, attitude: &str) -> Result<(), Refusal> {
        let from = self.ask(from, "GetAttitudeAgent", &[])?;
        let to = self.ask(to, "GetAttitudeAgent", &[])?;
        let from = from.object().ok_or_else(gone)?;
        to.object().ok_or_else(gone)?;
        let args = [Arg::Held(&to), Arg::Text(attitude)];
        self.call(from, "SetAttitudeTowards", &args)
    }
}

impl Engine for Cyberpunk {
    fn turn_on(&self) -> Result<(), Refusal> {
        mb_cyberpunk_call::turn_on().map_err(|e| unavailable(&e))
    }

    fn look(&self, npcs: Vec<u64>) -> Result<(bool, HashMap<u64, Traits>), Refusal> {
        let friends = lock(&self.friends).clone();
        let (combat, all, calm) = inside(move |s| {
            let mut all = HashMap::new();
            let mut calm = Vec::new();
            for id in npcs {
                let Ok((_held, object)) = s.puppet(id) else {
                    continue;
                };
                let dynamic = s.g.call_static("entEntityID", "IsDynamic", &[Arg::Id(id)]);
                let dynamic = dynamic.and_then(|r| r.value()).map_err(broken)?;
                let hostile = s.yes(object, "IsHostile")?;
                let traits = Traits {
                    hostile,
                    dynamic: dynamic.is_true(),
                    health: hostile.then(|| s.points(id)).and_then(Result::ok),
                };
                all.insert(id, traits);
                for (friend, known) in friends.iter().filter(|_| hostile) {
                    if !known.contains(&id)
                        && let Ok((_held, body)) = s.puppet(*friend)
                    {
                        s.attitude(body, object, "AIA_Neutral")?;
                        calm.push((*friend, id));
                    }
                }
            }
            Ok((s.yes(s.player, "IsInCombat")?, all, calm))
        })?;
        let mut friends = lock(&self.friends);
        for (friend, id) in calm {
            if let Some(known) = friends.get_mut(&friend) {
                known.insert(id);
            }
        }
        Ok((combat, all))
    }

    fn befriend(&self, npc: u64) -> Result<(), Refusal> {
        inside(move |s| {
            let (_held, object) = s.puppet(npc)?;
            s.attitude(object, s.player, "AIA_Friendly")?;
            s.steady(object)?;
            s.immortal(npc, true)
        })?;
        let mut friends = lock(&self.friends);
        if friends.len() > 16 {
            friends.clear(); // de salas anteriores
        }
        friends.insert(npc, HashSet::new());
        Ok(())
    }

    fn dress(&self, npc: u64, look: &str) -> Result<(), Refusal> {
        let look = cname(look);
        inside(move |s| {
            let (_held, object) = s.puppet(npc)?;
            s.call(object, "ScheduleAppearanceChange", &[Arg::Id(look)])
        })
    }

    fn may_bind(&self, npc: u64) -> Result<(), Refusal> {
        inside(move |s| {
            let (_held, object) = s.puppet(npc)?;
            if s.yes(object, "IsQuest")? {
                return Err(unavailable("este personagem é de uma missão deste save"));
            }
            if s.yes(object, "IsDead")? {
                return Err(unavailable("este personagem já morreu aqui"));
            }
            Ok(())
        })
    }

    fn guard(&self, entity: u64, on: bool) -> Result<(), Refusal> {
        let done = inside(move |s| {
            s.immortal(entity, on)?;
            // Perguntar é o que faz o jogo guardar a vida onde a leitura a acha.
            if on {
                let _ = s.health(entity);
            }
            Ok(())
        });
        match done {
            // Já se foi: não há o que soltar.
            Err((ResultCode::NotFound, _)) if !on => Ok(()),
            done => done,
        }
    }

    fn set_health(&self, entity: u64, fraction: f64) -> Result<(), Refusal> {
        inside(move |s| s.set_health(entity, fraction * 100.0))
    }

    fn hurt(&self, entity: u64, amount: f64) -> Result<(), Refusal> {
        inside(move |s| {
            let (now, max) = s.health(entity)?;
            let left = now - amount / max * 100.0;
            if entity == 0 {
                tracing::info!(
                    "co-op: golpe da sala no jogador: {amount:.0}, vida {now:.0}% -> {left:.0}%"
                );
                return s.set_health(0, left);
            }
            let (_held, object) = s.puppet(entity)?;
            if s.yes(object, "IsQuest")? {
                return s.set_health(entity, left.max(SPARED.min(now)));
            }
            if left <= 0.0 {
                return s.kill(entity);
            }
            s.set_health(entity, left)
        })
    }

    fn kill(&self, npc: u64) -> Result<(), Refusal> {
        inside(move |s| s.kill(npc))
    }

    fn striker(&self, npc: u64) -> Result<u64, Refusal> {
        inside(move |s| {
            let (_held, object) = s.puppet(npc)?;
            let by = s.ask(object, "GetLastHitInstigator", &[])?;
            by.object().map_or(Ok(0), |by| s.id_of(by))
        })
    }

    fn loot(&self, entity: u64) -> Result<Option<Vec<Item>>, Refusal> {
        inside(move |s| {
            let held = s.find(entity)?;
            let object = held.object().ok_or_else(gone)?;
            if let Ok((_held, puppet)) = s.puppet(entity) {
                if !s.yes(puppet, "IsDead")? {
                    return Err(unavailable("este personagem está vivo"));
                }
                if !s.yes(puppet, "WasLootGenerated")? {
                    return Ok(None);
                }
            }
            s.items(object).map(Some)
        })
    }

    fn trade(&self, body: u64, give: Vec<Item>, remove: Vec<Item>) -> Result<(), Refusal> {
        inside(move |s| {
            let system = s.system("gameTransactionSystem")?;
            let held = (body != 0).then(|| s.find(body)).transpose()?;
            if let Some(from) = held.as_ref().and_then(Held::object) {
                for i in &remove {
                    let args = [
                        Arg::Object(from),
                        Arg::Id(i.record),
                        Arg::Int(i.count.into()),
                    ];
                    if !s.ask(system, "RemoveItemByTDBID", &args)?.is_true() {
                        tracing::info!("co-op: {} não saiu do corpo", i.name);
                    }
                }
            }
            let mut given = give.is_empty();
            for i in &give {
                let args = [
                    Arg::Object(s.player),
                    Arg::Id(i.record),
                    Arg::Int(i.count.into()),
                ];
                let done = s
                    .ask(system, "GiveItemByTDBID", &args)
                    .is_ok_and(|r| r.is_true());
                given |= done;
                if !done {
                    tracing::warn!("co-op: o jogo não deu {}", i.name);
                }
            }
            // Falhar com parte entregue faria a sala mandar tudo de novo.
            given
                .then_some(())
                .ok_or_else(|| unavailable("o jogo não aceitou os itens"))
        })
    }

    fn offer_loot(&self, entity: u64, on: bool) -> Result<(), Refusal> {
        const CLASS: &str = "gameSetLootInteractionAccessibilityEvent";
        let done = inside(move |s| {
            let held = s.find(entity)?;
            let object = held.object().ok_or_else(gone)?;
            if !s.is(object, "ScriptedPuppet")? {
                return s.offer_container(object, on);
            }
            let event = s.create(CLASS, &[("accessible", Arg::Bool(on))])?;
            s.call(object, "QueueEvent", &[Arg::Held(&event)])
        });
        match done {
            Err((ResultCode::NotFound, _)) if on => Ok(()),
            done => done,
        }
    }

    fn drive(&self, moves: Vec<Move>) -> Result<(), Refusal> {
        inside(move |s| {
            if s.yes(s.system("gameTimeSystem")?, "IsPausedState")? {
                return Ok(()); // com o menu aberto o mundo para, e as ordens se empilhariam
            }
            let mut wrong = Ok(());
            for m in &moves {
                let reach = m.reach.as_ref().map_or(Ok(()), |r| s.reach(m.entity, r));
                wrong = wrong.and(s.step(m.entity, m.step)).and(reach);
            }
            wrong
        })
    }

    fn seconds(&self) -> Result<i64, Refusal> {
        inside(|s| {
            let now = s.ask(s.system("gameTimeSystem")?, "GetGameTime", &[])?;
            Ok(now.int())
        })
    }

    fn pressed(&self) -> Pressed {
        let mut all = self.vr.map_or_else(Pressed::default, |vr| vr());
        let mut process = 0;
        // SAFETY: consultas ao Windows; o ponteiro é de uma variável nossa.
        let (front, key) = unsafe {
            GetWindowThreadProcessId(GetForegroundWindow(), &raw mut process);
            let front = process == std::process::id();
            (front, front && GetAsyncKeyState(INTERACT) < 0)
        };
        all.button |= key || front && self.pad();
        all
    }

    fn playing(&self) -> Result<bool, Refusal> {
        inside(|s| {
            if s.yes(s.system("gameTimeSystem")?, "IsPausedState")? {
                return Ok(false);
            }
            let (board, definition) = s.board("UIInteractions")?;
            let hub = s.g.get(
                definition.object().ok_or_else(gone)?,
                "InteractionChoiceHub",
            );
            let hub = hub.map_err(broken)?;
            let hub = s.ask(
                board.object().ok_or_else(gone)?,
                "GetVariant",
                &[Arg::Held(&hub)],
            )?;
            // O jogo está oferecendo outra coisa: o botão é dela.
            let other = hub.inside().map(|h| s.g.field(&h, "active"));
            Ok(!other.is_some_and(|a| a.is_ok_and(|a| a.is_true())))
        })
    }

    fn things(&self, center: Option<At>, radius: f64) -> Result<Vec<Thing>, Refusal> {
        let radius = if center.is_some() { THINGS_M } else { radius };
        inside(move |s| s.things(radius))
    }

    fn notice(&self, text: Option<&str>) -> Result<(), Refusal> {
        let text = text.map(str::to_owned);
        let mut line = lock(&self.line);
        let old = line.take();
        *line = inside(move |s| {
            if let Some(old) = old {
                s.subtitle("HideDialogLine", "CRUID", &Arg::Id(old))?;
            }
            let Some(text) = text else { return Ok(None) };
            let id = cname(&format!("modbridge-coop-{text}"));
            s.line(id, &text, None)?;
            Ok(Some(id))
        })?;
        Ok(())
    }

    fn mark(&self, entity: u64, name: Option<&str>) -> Result<(), Refusal> {
        let name = name.map(str::to_owned);
        let old: Vec<_> = lock(&self.marks).iter().map(|(k, v)| (*k, *v)).collect();
        let (left, new) = inside(move |s| {
            let mut left = HashMap::new();
            for (id, mark) in old {
                // Também as de quem já se foi.
                if id == entity || s.find(id).is_err() {
                    s.unmark(id, mark)?;
                } else {
                    left.insert(id, mark);
                }
            }
            Ok((left, name.map(|n| s.mark(entity, &n)).transpose()))
        })?;
        let mut marks = lock(&self.marks);
        *marks = left;
        if let Some(mark) = new? {
            marks.insert(entity, mark);
        }
        Ok(())
    }
}

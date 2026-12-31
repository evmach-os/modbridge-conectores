//! Só para as provas: um amigo de mentira ao lado do Leon, que faz o que ele faz, passando pelo mesmo texto e pelos mesmos números da rede. Com
//! `MODBRIDGE_ESPELHO=C:\...\espelho.csv` na abertura do jogo, nasce um policial a 1,2 m; o arquivo ganha uma linha por quadro, com os graus
//! entre o giro de cada junta do Leon e o da mesma junta dele, e os movimentos em curso.
//!
//! `MODBRIDGE_ESPELHO_INIMIGO` faz o mesmo com dois aldeões: um é do jogo, e o outro recebe dele só o que a sala mandaria.

use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufWriter, Write as _};
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use mb_coop::{Body as Seen, Pose, Someone};
use mb_loader::memory::{Memory, ProcessMemory};
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::joints::Joints;
use mb_re_types::object::{Family, Slot, function, some, text};
use mb_vr_hands::limb::quat;

use super::Tools;
use super::body::{self, Body};
use super::foes::Foes;
use super::moves::Tracker;
use crate::link::{Being, Is, Remake};

type Number = extern "system-unwind" fn(Object, Object) -> i32;
type By = extern "system-unwind" fn(Object, Object, i32) -> u32;
type By2 = extern "system-unwind" fn(Object, Object, i32) -> Object;
type Get = extern "system-unwind" fn(Object, Object) -> Object;

/// Ao lado dele, para a direita.
const ASIDE_M: f32 = 1.2;
/// O jogo assenta antes de se pedir o corpo; e o tempo entre um pedido e outro.
const WAIT: Duration = Duration::from_secs(5);
const MOST: i32 = 512;
/// As primeiras juntas, da raiz ao tronco, também saem inteiras.
const HIPS: usize = 6;

fn told(all: &[super::moves::Seen]) -> String {
    let one = |s: &super::moves::Seen| format!("{s:?}");
    all.iter().map(one).collect::<Vec<_>>().join(" ")
}

fn named(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from)
}

fn friend_file() -> Option<&'static PathBuf> {
    static FILE: OnceLock<Option<PathBuf>> = OnceLock::new();
    FILE.get_or_init(|| named("MODBRIDGE_ESPELHO")).as_ref()
}

fn foe_file() -> Option<&'static PathBuf> {
    static FILE: OnceLock<Option<PathBuf>> = OnceLock::new();
    (FILE.get_or_init(|| named("MODBRIDGE_ESPELHO_INIMIGO"))).as_ref()
}

fn file() -> Option<&'static PathBuf> {
    friend_file().or_else(foe_file)
}

pub fn on() -> bool {
    friend_file().is_some()
}

pub fn foes_on() -> bool {
    foe_file().is_some()
}

struct Calls {
    joints: Joints,
    count: Number,
    hash: By,
    name: Get,
    bits: By,
    updater: Get,
    people: Family,
    fit: Slot,
    /// O que o jogo prende na arma por fora da animação (`PlayerBodyWeaponArmFitDriver`): o tipo, a força, o estado e o limite da mão.
    fits: [Slot; 4],
    layers: Number,
    layer: By2,
    /// De que variação é o banco que a camada toca, e a que ela pede só para si.
    types: [Number; 2],
    extras: Number,
    extra: By2,
    banks: [Get; 2],
    path: Get,
}

static CALLS: OnceLock<Calls> = OnceLock::new();
static PAIR: Mutex<Option<Pair>> = Mutex::new(None);

/// Os dois corpos de agora: a animação do Leon, o corpo dele e o do outro.
struct Pair {
    motion: Object,
    bodies: [Object; 2],
    doing: String,
    /// O que cada um toca de verdade: a camada, o movimento, o quadro e o peso.
    playing: String,
    apart: [f32; 2],
    guns: [Option<Object>; 2],
    /// O tipo, a força, o estado e o limite da mão esquerda na arma.
    fit: String,
    kinds: String,
    /// O giro e a altura da câmera de quem joga.
    looks: String,
}
// SAFETY: é do quadro em que foi deixado, e só a thread do motor que o roda o usa, no mesmo quadro.
unsafe impl Send for Pair {}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn find(types: &Db) -> Result<(), String> {
    const MOTION: &str = "via.motion.Motion";
    const LAYER: &str = "via.motion.TreeLayer";
    const FIT: &str = "chainsaw.PlayerBodyWeaponArmFitDriver";
    // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
    let calls = unsafe {
        Calls {
            joints: Joints::find(types)?,
            count: function(types, MOTION, "get_JointCount", &[])?,
            hash: function(types, MOTION, "getJointNameHashByIndex", &[])?,
            name: function(types, "via.Joint", "get_Name", &[])?,
            bits: function(types, MOTION, "getJointMaskGroupBits", &["System.UInt32"])?,
            updater: function(types, "chainsaw.CharacterContext", "get_BodyUpdater", &[])?,
            people: Family::of(types, "chainsaw.PlayerBodyUpdater")?,
            fit: Slot::of(
                types,
                "chainsaw.PlayerBodyUpdater",
                "<WeaponArmFitDriver>k__BackingField",
            )?,
            fits: [
                Slot::of(types, FIT, "correctionType")?,
                Slot::of(types, FIT, "<correctionRate>k__BackingField")?,
                Slot::of(types, FIT, "<state>k__BackingField")?,
                Slot::of(types, FIT, "<restrictionHandRate>k__BackingField")?,
            ],
            layers: function(types, MOTION, "getLayerCount", &[])?,
            layer: function(types, MOTION, "getLayer", &[])?,
            types: [
                function(types, LAYER, "get_MotionBankType", &[])?,
                function(types, LAYER, "get_LocalBankType", &[])?,
            ],
            extras: function(types, MOTION, "getDynamicMotionBankCount", &[])?,
            extra: function(types, MOTION, "getDynamicMotionBank", &[])?,
            banks: [
                function(types, "via.motion.DynamicMotionBank", "get_MotionBank", &[])?,
                function(types, "via.motion.DynamicMotionBank", "get_MotionList", &[])?,
            ],
            path: function(types, "via.ResourceHolder", "get_ResourcePath", &[])?,
        }
    };
    _ = CALLS.set(calls);
    Ok(())
}

pub fn waiting() -> bool {
    file().is_some() && lock(&PAIR).is_some()
}

/// O amigo de mentira.
#[derive(Default)]
pub struct Mirror {
    code: Option<u32>,
    tried: Option<Instant>,
    asks: String,
    hand: String,
}

impl Mirror {
    /// Um quadro da sala. Devolve o corpo que acaba de ser pedido.
    pub fn step(&mut self, game: &Remake, all: &[Being], me: &Someone) -> Option<(u32, Body)> {
        if self
            .code
            .is_some_and(|code| all.iter().any(|b| b.code == code))
        {
            return None;
        }
        if self.tried.get_or_insert_with(Instant::now).elapsed() < WAIT {
            return None;
        }
        self.tried = Some(Instant::now());
        let pose = beside(me);
        let made = game.create(body::sheet(""), pose.at, pose.yaw);
        match made {
            Ok(code) => {
                super::tell(&format!("espelho: corpo {code:#010x}"));
                *self = Self {
                    code: Some(code),
                    tried: self.tried,
                    ..Self::default()
                };
                Some((code, Body::new(pose)))
            }
            Err((_, why)) => {
                super::tell(&format!("espelho: {why}"));
                None
            }
        }
    }

    pub fn code(&self) -> Option<u32> {
        self.code
    }

    /// O que a sala entregaria ao corpo: só o que mudou.
    pub fn send(&mut self, me: &Someone, to: &mut Body) {
        // De lado, para a foto mostrar o que ele tem na mão.
        let turned = crate::carry::written("giro-dele.txt");
        let mut pose = beside(me);
        pose.yaw += turned.trim().parse::<f32>().unwrap_or(0.0);
        // Um movimento escolhido, no lugar do que o Leon faz agora: o corpo é só da animação, como o de quem joga no monitor.
        let chosen = crate::carry::written("movimento-dele.txt");
        if !chosen.trim().is_empty() {
            pose.body = None;
        }
        to.guide(pose);
        let mut asks = me.asks.clone();
        if crate::carry::asked("lanterna-dele.txt") {
            asks = format!("{asks} {}", super::lamp::word());
        }
        if !chosen.trim().is_empty() {
            asks = chosen.trim().into();
        }
        if self.asks != asks {
            self.asks = asks;
            to.ask(&self.asks);
        }
        // Outra arma na mão dele, do `arma-dele.txt`: assim se vê uma que o Leon não tem.
        let said = crate::carry::written("arma-dele.txt");
        let hand = match said.trim() {
            "" => &me.hand,
            other => other,
        };
        if self.hand != *hand {
            self.hand = hand.into();
            to.equip(&self.hand);
        }
        // Com os mesmos milésimos da rede.
        let net = |v: &f32| (v * 1000.0).round() / 1000.0;
        to.point(&me.blend.iter().map(net).collect::<Vec<_>>());
        if me.striking {
            to.shoot();
        }
    }

    /// Deixa os dois corpos para a medida, depois da animação.
    pub fn compare(&self, c: Object, tools: &Tools, me: Object, other: Object, one: &Someone) {
        leave(
            c,
            tools,
            [me, other],
            one.asks.clone(),
            [one.pitch, one.yaw],
        );
    }
}

fn leave(c: Object, tools: &Tools, [me, other]: [Object; 2], doing: String, apart: [f32; 2]) {
    let motion = tools.moves.motion_of(c, me);
    if let (Some(a), Some(b), Some(calls)) = (motion, tools.moves.motion_of(c, other), CALLS.get())
    {
        for (who, motion, of) in [("leon", a, me), ("amigo", b, other)] {
            let bits: Vec<_> = (0..24)
                .map(|n| format!("{:x}", (calls.bits)(c, motion, n)))
                .collect();
            let built = tools.moves.build_of(c, of);
            once(&format!(
                "espelho: {who}: {built} máscaras {}",
                bits.join(" ")
            ));
        }
    }
    let bodies = [me, other].map(|who| tools.body.spot(c, who));
    if motion.is_none() || bodies.contains(&None) {
        once(&format!(
            "espelho: sem corpo: {} {bodies:?}",
            motion.is_some()
        ));
    }
    *lock(&PAIR) = motion
        .zip(bodies[0])
        .zip(bodies[1])
        .map(|((m, a), b)| Pair {
            motion: m,
            bodies: [a, b],
            doing,
            playing: [me, other]
                .map(|who| {
                    let values = tools.moves.foe_values(c, who);
                    format!("{} val {values:?}", told(&tools.moves.seen(c, who, 16)))
                })
                .join(" | "),
            apart,
            guns: (tools.body.body_of(c, other))
                .map_or([None; 2], |body| tools.weapon.both(c, me, body)),
            fit: fit(c, me),
            looks: (tools.body.looks_at(c, me))
                .map_or(String::new(), |[yaw, up]| format!("{yaw:.1} {up:.1}")),
            kinds: [me, other]
                .map(|who| kinds(c, tools.moves.motion_of(c, who)))
                .join(" | "),
        });
}

/// A variação do banco que cada camada toca; e, uma vez cada, a lista dos bancos do corpo.
fn kinds(c: Object, motion: Option<Object>) -> String {
    let Some((calls, m)) = CALLS.get().zip(motion) else {
        return String::new();
    };
    let count = (calls.extras)(c, m).clamp(0, 64);
    let all = (0..count).filter_map(|i| some((calls.extra)(c, m, i)));
    let name = |b: Object| {
        let of = calls.banks.iter().find_map(|get| some(get(c, b)))?;
        text((calls.path)(c, of)).map(|p| p.rsplit('/').next().unwrap_or_default().to_string())
    };
    let all: Vec<_> = all.map(|b| name(b).unwrap_or_default()).collect();
    once(&format!("espelho: bancos: {}", all.join(" ")));
    let one = |i: i32| {
        let layer = some((calls.layer)(c, m, i))?;
        let [now, own] = calls.types.map(|get| get(c, layer));
        Some(format!("{i}:{now}/{own}"))
    };
    let count = (calls.layers)(c, m).clamp(0, 16);
    (0..count).filter_map(one).collect::<Vec<_>>().join(" ")
}

fn fit(c: Object, me: Object) -> String {
    let read = || {
        let calls = CALLS.get()?;
        let updater = some((calls.updater)(c, me)).filter(|u| calls.people.has(*u))?;
        let fit = calls.fit.get(updater)?;
        let n = |i: usize| ProcessMemory.u32(calls.fits[i].at(fit)?);
        let real = |i: usize| n(i).map(f32::from_bits);
        Some(format!(
            "{:?} {:?} {:?} {:?}",
            n(0)?,
            real(1)?,
            n(2)?,
            real(3)?
        ))
    };
    read().unwrap_or_default()
}

fn once(what: &str) {
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut said = lock(&SAID);
    if said.len() < 120 && !said.iter().any(|s| s == what) {
        said.push(what.into());
        super::tell(what);
    }
}

/// `MODBRIDGE_ESPELHO_TIPO=Ch1c8z0`: outro inimigo no lugar do aldeão.
fn sheet() -> String {
    let kind = std::env::var("MODBRIDGE_ESPELHO_TIPO").unwrap_or_else(|_| "Ch1c0z0".into());
    format!("chainsaw.{kind}SpawnParam")
}

/// Os dois aldeões.
#[derive(Default)]
pub struct Villagers {
    codes: [Option<u32>; 2],
    placed: [bool; 2],
    tried: Option<Instant>,
    foes: Foes,
    tracker: Tracker,
    which: Option<u32>,
}

impl Villagers {
    /// Um quadro.
    pub fn step(&mut self, game: &Remake, all: &[Being], tools: &Tools) {
        let c = game.context();
        let Some(me) = all.iter().find(|b| b.is == Is::Player) else {
            return;
        };
        let find = |code: u32| all.iter().find(|b| b.code == code);
        let (at, turn) = game.place(me);
        let yaw = crate::link::yaw(turn);
        let ahead = |far: f32, aside: f32| {
            let (s, c) = yaw.to_radians().sin_cos();
            [
                at[0] + s * far + c * aside,
                at[1],
                at[2] + c * far - s * aside,
            ]
        };
        let waited = |t: Option<Instant>| t.is_none_or(|t| t.elapsed() >= WAIT);
        for i in 0..2 {
            let here = self.codes[i].and_then(find);
            let place = ahead(7.0, i as f32 * 1.5);
            let Some(b) = here else {
                if waited(self.tried) {
                    self.tried = Some(Instant::now());
                    let made = game.create(&sheet(), place, yaw + 180.0);
                    super::tell(&format!("espelho: aldeão {i}: {made:?}"));
                    (self.codes[i], self.placed[i]) = (made.ok(), false);
                }
                return;
            };
            if !std::mem::replace(&mut self.placed[i], true) {
                once(&format!("espelho: aldeão {i} nasceu"));
                let pose = Pose {
                    at: place,
                    yaw: yaw + 180.0,
                    ..Pose::default()
                };
                _ = tools.body.put_who(c, b.who, &pose);
                if i == 0 {
                    game.point_out(b, me);
                }
            }
        }
        let [Some(one), Some(two)] = self.codes.map(|code| code.and_then(find)) else {
            return;
        };
        // O que a sala mandaria: o movimento, o ponto dele e o lugar.
        let seen = tools.moves.seen(c, one.who, 1);
        let first = seen.first().copied();
        let now = self.tracker.follow(seen);
        let which = now.first().and_then(super::moves::number);
        if let Some(which) = which
            && self.which.replace(which) != Some(which)
        {
            self.foes.play(two.code, which);
        }
        if let Some(s) = first {
            let tempo = mb_coop::Tempo {
                at: s.frame,
                pace: s.speed * 60.0,
            };
            self.foes.tempo(two.code, tempo);
            // `MODBRIDGE_ESPELHO_CRU` = como era antes, para comparar.
            if named("MODBRIDGE_ESPELHO_CRU").is_none() {
                (self.foes).blend(two.code, &tools.moves.foe_values(c, one.who));
            }
        }
        let (at, turn) = game.place(one);
        let yaw = crate::link::yaw(turn);
        let (s, k) = yaw.to_radians().sin_cos();
        let pose = Pose {
            at: [at[0] + k * ASIDE_M, at[1], at[2] - s * ASIDE_M],
            yaw,
            ..Pose::default()
        };
        self.foes.lead(two.code, mb_coop::Led::Away);
        self.foes.guide(two.code, &pose);
        let only = |b: &&Being| b.code == two.code;
        let only: Vec<Being> = all.iter().filter(only).cloned().collect();
        (self.foes).step(game, &only, None, &[], &tools.foes(), |b, pose| {
            _ = tools.body.put_who(c, b.who, pose);
        });
        let doing = now.first().map(|m| format!("0:{}.{}", m.bank, m.id));
        leave(
            c,
            tools,
            [one.who, two.who],
            doing.unwrap_or_default(),
            [0.0, yaw],
        );
    }
}

/// A pose como chegaria pela rede: o corpo passa pelos mesmos números de 32 bits.
fn beside(me: &Someone) -> Pose {
    let body = me.body.as_ref().and_then(Seen::pack);
    let right = (me.yaw + 90.0).to_radians();
    let [x, y, z] = me.at;
    Pose {
        at: [x - right.sin() * ASIDE_M, y, z + right.cos() * ASIDE_M],
        yaw: me.yaw,
        pitch: me.pitch,
        flags: me.flags,
        body: body.as_ref().and_then(Seen::unpack),
        ..Pose::default()
    }
}

struct Sheet {
    to: Sender<String>,
    began: Instant,
    joints: Vec<u32>,
}

/// Escreve fora do quadro: o disco já segurou o jogo por 10 segundos aqui.
fn aside(file: File) -> Sender<String> {
    let (to, lines) = channel::<String>();
    std::thread::spawn(move || {
        let mut file = BufWriter::new(file);
        while let Ok(line) = lines.recv() {
            _ = writeln!(file, "{line}");
            for line in lines.try_iter() {
                _ = writeln!(file, "{line}");
            }
            // O jogo pode ser fechado a qualquer hora.
            _ = file.flush();
        }
    });
    to
}

static SHEET: Mutex<Option<Sheet>> = Mutex::new(None);

/// Logo antes do desenho, com os dois corpos prontos.
pub fn measure(c: Object) {
    let (Some(pair), Some(calls), Some(file)) = (lock(&PAIR).take(), CALLS.get(), file()) else {
        return;
    };
    let mut sheet = lock(&SHEET);
    if sheet.is_none() {
        *sheet = begin(c, calls, &pair, file);
    }
    let Some(sheet) = sheet.as_mut() else { return };
    let ends = pair.bodies.map(|b| ends(c, calls, b));
    let both = pair.bodies.map(|b| calls.joints.of(c, b, &sheet.joints));
    let [Some(mine), Some(theirs)] = both else {
        once("espelho: um dos corpos perdeu as juntas");
        return;
    };
    let local = |j: &Object| quat(calls.joints.local(c, *j).rotation).normalized();
    let apart: Vec<f32> = (mine.iter().zip(&theirs))
        .map(|(a, b)| degrees(local(a), local(b)))
        .collect();
    let middle = apart.iter().sum::<f32>() / apart.len().max(1) as f32;
    let worst = apart.iter().copied().fold(0.0, f32::max);
    let [pitch, yaw] = pair.apart;
    let mut line = format!(
        "{};{middle:.2};{worst:.2};{pitch:.1};{yaw:.1};{}",
        sheet.began.elapsed().as_millis(),
        pair.doing
    );
    for a in apart {
        _ = write!(line, ";{a:.1}");
    }
    _ = write!(line, ";{}", pair.playing);
    for all in [&mine, &theirs] {
        for j in all.iter().take(HIPS) {
            let q = local(j);
            _ = write!(line, ";{:.4} {:.4} {:.4} {:.4}", q.x, q.y, q.z, q.w);
        }
    }
    for (i, _) in ENDS.iter().enumerate() {
        match (&ends[0], &ends[1]) {
            (Some(a), Some(b)) => {
                let cm = a[i].distance(b[i]) * 100.0;
                let [a, b] = [a[i], b[i]].map(|v| format!("{:.2} {:.2} {:.2}", v.x, v.y, v.z));
                _ = write!(line, ";{cm:.1};{a} | {b}");
            }
            _ => line += ";;",
        }
    }
    line += &guns(c, calls, &pair);
    _ = write!(line, ";{}", pair.looks);
    // O tronco de cada um no mundo: a cintura, o meio e o peito.
    for body in pair.bodies {
        line += ";";
        let names = mb_re_types::joints::numbers(&["Spine_0", "Spine_1", "Spine_2"]);
        for j in calls.joints.of(c, body, &names).unwrap_or_default() {
            let q = quat(calls.joints.world(c, j).rotation);
            _ = write!(line, "{:.5} {:.5} {:.5} {:.5} ", q.x, q.y, q.z, q.w);
        }
    }
    _ = sheet.to.send(line);
}

/// O que se compara em centímetros: em VR os ossos podem diferir, mas as mãos e a cabeça têm de chegar ao mesmo lugar.
const ENDS: [&str; 3] = ["L_Hand", "R_Hand", "Head"];

/// Onde elas estão, a partir dos pés e da frente do corpo.
fn ends(c: Object, calls: &Calls, body: Object) -> Option<[mb_vr::math::Vec3; 3]> {
    let mut names = vec![crate::hands::ROOT];
    names.extend(mb_re_types::joints::numbers(&ENDS));
    let all = calls.joints.of(c, body, &names)?;
    let at = |i: usize| crate::hands::pose(calls.joints.world(c, all[i]));
    let feet = crate::hands::pose(calls.joints.whole(c, body)).position;
    let space = mb_vr_hands::puppet::space(feet, at(0).rotation.heading()).inverse();
    Some([1, 2, 3].map(|i| space.transform_point(at(i).position)))
}

/// A arma de cada um: o cano no mundo (giro e altura), o lugar e o giro dela a partir da mão direita, e os da mão esquerda a partir dela.
fn guns(c: Object, calls: &Calls, pair: &Pair) -> String {
    let clock = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let clock = clock.map_or(0, |t| t.as_millis());
    let mut line = format!(";{clock};{};{}", pair.kinds, pair.fit);
    let names = mb_re_types::joints::numbers(&["R_Hand", "L_Hand"]);
    for (body, gun) in pair.bodies.iter().zip(pair.guns) {
        line += ";";
        let hands = calls.joints.of(c, *body, &names);
        let (Some(gun), Some(hands)) = (gun, hands) else {
            continue;
        };
        let gun = crate::hands::pose(calls.joints.whole(c, gun));
        let [right, left] = [0, 1].map(|i| crate::hands::pose(calls.joints.world(c, hands[i])));
        let ahead = gun.rotation.rotate(mb_vr::math::Vec3::new(0.0, 0.0, 1.0));
        let (yaw, up) = (ahead.x.atan2(ahead.z), ahead.y.clamp(-1.0, 1.0).asin());
        _ = write!(line, "{:.1} {:.1}", yaw.to_degrees(), up.to_degrees());
        for p in [right.inverse() * gun, gun.inverse() * left] {
            let (p, q) = (p.position, p.rotation);
            _ = write!(
                line,
                " {:.4} {:.4} {:.4} {:.4} {:.4} {:.4} {:.4}",
                p.x, p.y, p.z, q.x, q.y, q.z, q.w
            );
        }
    }
    line
}

fn degrees(a: mb_vr::math::Quat, b: mb_vr::math::Quat) -> f32 {
    let dot = a.x * b.x + a.y * b.y + a.z * b.z + a.w * b.w;
    (2.0 * dot.abs().min(1.0).acos()).to_degrees()
}

/// O cabeçalho, com as juntas que os dois têm.
fn begin(c: Object, calls: &Calls, pair: &Pair, file: &PathBuf) -> Option<Sheet> {
    let count = (calls.count)(c, pair.motion).clamp(0, MOST);
    let mut joints: Vec<u32> = (0..count)
        .map(|i| (calls.hash)(c, pair.motion, i))
        .collect();
    joints.retain(|n| {
        let has = |b: &Object| calls.joints.of(c, *b, &[*n]).is_some();
        pair.bodies.iter().all(has)
    });
    once(&format!("espelho: {} juntas de {count}", joints.len()));
    let named = calls.joints.of(c, pair.bodies[0], &joints)?;
    let to = aside(File::create(file).ok()?);
    let mut line = "ms;media;pior;altura;giro;movimentos".to_string();
    for (joint, n) in named.iter().zip(&joints) {
        let name = text((calls.name)(c, *joint)).unwrap_or_else(|| n.to_string());
        _ = write!(line, ";{name}");
    }
    line += ";tocam";
    for who in ["leon", "dele"] {
        for i in 0..HIPS.min(joints.len()) {
            _ = write!(line, ";{who}{i}");
        }
    }
    for end in ENDS {
        _ = write!(line, ";cm_{end};onde_{end}");
    }
    line += ";hora;tipos;prende;arma_leon;arma_dele;camera;tronco_leon;tronco_dele";
    to.send(line).ok()?;
    super::tell(&format!(
        "espelho: {} juntas em comum de {count}",
        joints.len()
    ));
    Some(Sheet {
        to,
        began: Instant::now(),
        joints,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_other_one_stands_at_the_right() {
        let me = Someone {
            at: [1.0, 0.0, 2.0],
            ..Someone::default()
        };
        // De frente para +Z, a direita é −X.
        let pose = beside(&me);
        assert!((pose.at[0] - (1.0 - ASIDE_M)).abs() < 1e-4, "{:?}", pose.at);
        assert!((pose.at[2] - 2.0).abs() < 1e-4);
        let q = |deg: f32| mb_vr::math::Quat::from_yaw(deg.to_radians());
        assert!((degrees(q(10.0), q(40.0)) - 30.0).abs() < 0.01);
    }
}

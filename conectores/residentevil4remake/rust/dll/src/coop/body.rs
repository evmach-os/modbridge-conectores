//! O corpo de um amigo: um dos personagens que o jogo usa nas cenas, que não decide nada. O jogo cria, veste e desenha; aqui vão o lugar, o
//! giro e o movimento, que é um dos de quem joga.

use std::time::{Duration, Instant};

use mb_coop::{Look, Pose, choose};
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{Four, function, some};

use super::limbs::{self, Job};
use super::moves::{self, Heard, Playing};
use super::{Tools, weapon};
use crate::link::turn;

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Is = extern "system-unwind" fn(Object, Object) -> bool;
type Switch = extern "system-unwind" fn(Object, Object, bool);
type Where = extern "system-unwind" fn(*mut Four, Object, Object) -> *mut Four;
type Place = extern "system-unwind" fn(Object, Object, *const Four);

/// De quem a história é (`chainsaw.CharacterKindID`).
const HERO: i32 = 100_000;
/// O id, o nome, a ficha do jogo que cria cada um e o tipo dele (`chainsaw.CharacterKindID`).
const LOOKS: [(&str, &str, &str, i32); 2] = [
    (
        "policial-motorista",
        "Policial motorista",
        "chainsaw.Ch2b1z0SpawnParam",
        DRIVER,
    ),
    (
        "policial-passageiro",
        "Policial do passageiro",
        "chainsaw.Ch2b0z0SpawnParam",
        PASSENGER,
    ),
];

const DRIVER: i32 = 200_037;
const PASSENGER: i32 = 200_036;

/// O quepe faz parte da malha do corpo dos policiais. No motorista é uma parte só dele, que se esconde de quem o veste em VR.
pub fn hat(kind: i32) -> Option<u64> {
    (kind == DRIVER).then_some(2)
}

/// A roupa que se veste em VR no lugar desta. No do passageiro, o quepe e as mãos são a mesma parte: ele usa a farda do outro, quase
/// igual. Os amigos e o monitor continuam vendo a que ele escolheu.
pub fn from_inside(kind: i32) -> i32 {
    match kind {
        PASSENGER => DRIVER,
        kind => kind,
    }
}

/// A primeira é a do herói: o corpo do amigo nasce de um policial, e veste a roupa dele ([`clothes`]).
pub fn looks() -> Vec<Look> {
    let hero = Look::new("leon", "Leon");
    let all = LOOKS.iter().map(|(id, name, ..)| Look::new(id, name));
    std::iter::once(hero).chain(all).collect()
}

pub fn sheet(look: &str) -> &'static str {
    let looks = looks();
    let id = choose(&looks, look).map_or("", |l| &l.id);
    let found = LOOKS.iter().find(|l| l.0 == id);
    found.unwrap_or(&LOOKS[0]).2
}

/// De quem é a roupa desta aparência; vazia ou desconhecida = a do próprio corpo.
pub fn clothes(look: &str) -> Option<i32> {
    match look {
        "leon" => Some(HERO),
        look => LOOKS.iter().find(|l| l.0 == look).map(|l| l.3),
    }
}

/// A ficha de um tipo de personagem: `ch1_c0z0` é criado pela `Ch1c0z0SpawnParam`.
pub fn sheet_of(kind: &str) -> Option<String> {
    let (family, rest) = kind.strip_prefix("ch")?.split_once('_')?;
    let plain = |t: &str| !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric());
    (plain(family) && plain(rest)).then(|| format!("chainsaw.Ch{family}{rest}SpawnParam"))
}

pub struct Doing {
    pub aiming: bool,
    pub shooting: bool,
    /// Joga uma granada, ou luta de faca ou chute.
    pub attacking: bool,
    pub crouched: bool,
    pub running: bool,
}

impl Calls {
    /// Leva um corpo ao lugar e ao giro de uma pose.
    pub fn put(&self, c: Object, body: Object, pose: &Pose) -> Option<()> {
        let spot = some((self.transform)(c, body))?;
        let [x, y, z] = pose.at;
        (self.place)(c, spot, &Four([x, y, z, 0.0]));
        (self.turn)(c, spot, &turn(pose.yaw));
        Some(())
    }

    /// O mesmo, com o personagem dono do corpo.
    pub fn put_who(&self, c: Object, who: Object, pose: &Pose) -> Option<()> {
        self.put(c, some((self.body)(c, who))?, pose)
    }

    /// O `via.Transform` do corpo de alguém.
    pub fn spot(&self, c: Object, who: Object) -> Option<Object> {
        some((self.transform)(c, self.body_of(c, who)?))
    }

    /// Para que altura a câmera de quem joga olha, em graus: é para lá que ele mira.
    pub fn pitch(&self, c: Object, me: Object) -> Option<f32> {
        let camera = some((self.camera)(c, me))?;
        let mut turn = Four([0.0; 4]);
        (self.looks)(&mut turn, c, camera);
        up(turn.0)
    }

    /// Prova: o giro e a altura para onde a câmera de quem joga olha, em graus.
    #[cfg(debug_assertions)]
    pub fn looks_at(&self, c: Object, me: Object) -> Option<[f32; 2]> {
        let camera = some((self.camera)(c, me))?;
        let mut turn = Four([0.0; 4]);
        (self.looks)(&mut turn, c, camera);
        let [x, y, z, w] = turn.0;
        // A frente da câmera é −Z.
        let (ax, az) = (-2.0 * (x * z + w * y), -(1.0 - 2.0 * (x * x + y * y)));
        Some([ax.atan2(az).to_degrees(), up(turn.0)?])
    }

    pub fn body_of(&self, c: Object, who: Object) -> Option<Object> {
        some((self.body)(c, who))
    }
}

/// Para cima, em graus, de um giro cuja frente é −Z.
pub fn up([x, y, z, w]: [f32; 4]) -> Option<f32> {
    let ahead = 2.0 * (w * x - y * z);
    let length = x * x + y * y + z * z + w * w;
    (0.9..1.1)
        .contains(&length)
        .then(|| ahead.clamp(-1.0, 1.0).asin().to_degrees())
}

pub struct Calls {
    camera: Get,
    looks: Where,
    aiming: Is,
    running: [Is; 2],
    shooting: Is,
    throwing: Is,
    fighting: Is,
    crouched: Is,
    body: Get,
    transform: Get,
    draw: Switch,
    place: Place,
    turn: Place,
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        const PLAYER: &str = "chainsaw.PlayerBaseContext";
        const SPOT: &str = "via.Transform";
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                camera: function(
                    types,
                    "chainsaw.CharacterContext",
                    "get_CameraController",
                    &[],
                )?,
                looks: function(
                    types,
                    "chainsaw.MainCameraController",
                    "get_CameraRotation",
                    &[],
                )?,
                aiming: function(types, PLAYER, "get_IsHolding", &[])?,
                running: [
                    function(types, PLAYER, "get_IsRun", &[])?,
                    function(types, PLAYER, "get_IsSprint", &[])?,
                ],
                shooting: function(types, PLAYER, "get_IsShooting", &[])?,
                throwing: function(types, PLAYER, "get_IsThrowing", &[])?,
                fighting: function(types, PLAYER, "get_IsCombating", &[])?,
                crouched: function(types, PLAYER, "get_IsCrouch", &[])?,
                body: function(
                    types,
                    "chainsaw.CharacterContext",
                    "get_BodyGameObject",
                    &[],
                )?,
                transform: function(types, "via.GameObject", "get_Transform", &[])?,
                draw: function(types, "via.GameObject", "set_DrawSelf", &[])?,
                place: function(types, SPOT, "set_Position", &[])?,
                turn: function(types, SPOT, "set_Rotation", &[])?,
            })
        }
    }

    pub fn doing(&self, c: Object, me: Object) -> Doing {
        Doing {
            aiming: (self.aiming)(c, me),
            shooting: (self.shooting)(c, me),
            attacking: (self.throwing)(c, me) || (self.fighting)(c, me),
            crouched: (self.crouched)(c, me),
            running: self.running.iter().any(|is| is(c, me)),
        }
    }
}

/// De quanto em quanto tempo tentar de novo uma arma que o jogo ainda não carregou.
const AGAIN: Duration = Duration::from_secs(2);
/// De quanto em quanto tempo se pergunta às peças do cenário por um movimento que falta, e por quanto tempo o corpo fica com os delas.
const ASK_AGAIN: Duration = Duration::from_millis(400);
const LENT: Duration = Duration::from_secs(30);
/// A sala repete a cada quadro que o amigo está caído: sem ouvir isso por este tempo, ele se levantou.
const RISE: Duration = Duration::from_millis(300);
/// A arma que ainda não é a certa é trocada quando o jogo carregar a dele: quantas vezes se olha.
const TRIES: u32 = 10;
/// Sem lugar novo por este tempo (longe demais, ou sem sinal), o corpo some até o amigo voltar.
const HIDE: Duration = Duration::from_secs(2);
/// Tiros que chegam juntos, depois de uma falha da rede, não saem todos.
const MOST_SHOTS: u32 = 2;

/// O amigo é canhoto em VR: vai junto do que o corpo faz.
const LEFT_HANDED: &str = "canhoto";

pub fn left_handed() -> &'static str {
    LEFT_HANDED
}

pub struct Body {
    pub pose: Pose,
    /// Quando se ouviu pela última vez que ele está caído, e onde ele está.
    fell: Option<Instant>,
    guided: Option<Instant>,
    hidden: bool,
    wanted: Heard,
    left_handed: bool,
    points: limbs::Points,
    lamp: super::lamp::Lamp,
    pub clothes: super::dress::Wardrobe,
    /// As portas que se abriram no jogo dele e ainda estão abertas lá.
    pub doors: Vec<mb_coop::doors::Told>,
    pub area: Option<i32>,
    /// O veículo em que ele está, e onde esse veículo está, se é ele quem dirige.
    pub rides: Option<super::boats::Other>,
    /// A peça de um só em que ele está.
    pub uses: Vec<u32>,
    /// A cena em que ele espera a pessoa daqui, e onde.
    pub calls: Option<(mb_coop::SceneId, [f32; 3])>,
    /// Os bichos que fogem dele.
    pub scares: Vec<u32>,
    /// O fracasso da missão no jogo dele.
    pub fails: Option<u64>,
    /// Numa cena da história os dois fazem o mesmo papel, no mesmo lugar: o corpo dele sai da frente.
    pub aside: bool,
    /// O lugar dele no veículo daqui: vale mais do que o que a sala diz.
    pub seat: Option<Pose>,
    playing: Playing,
    hand: Option<i32>,
    /// O que está na mão do corpo, e quando se tentou pôr.
    armed: Option<i32>,
    tried: Option<Instant>,
    /// O objeto na mão dele, em que corpo, se é mesmo a arma dele, e quantas vezes já se procurou a certa.
    weapon: Option<usize>,
    of: usize,
    exact: bool,
    tries: u32,
    /// Os tiros dele que ainda não apareceram aqui.
    shots: u32,
    /// Preso num golpe, no jogo dele e aqui.
    pub holding: mb_coop::Holding,
    taken: bool,
    back: mb_coop::Back,
    /// Quando faltou ao corpo um movimento que uma peça do cenário tem.
    lent: Option<Instant>,
    /// Já se disse que o tiro dele saiu sem som ou sem clarão.
    mute: bool,
}

impl Body {
    pub fn new(pose: Pose) -> Self {
        Self {
            pose,
            fell: None,
            guided: None,
            hidden: false,
            wanted: Heard::read(moves::STANDING, Instant::now()),
            left_handed: false,
            points: limbs::Points::default(),
            lamp: super::lamp::Lamp::default(),
            clothes: super::dress::Wardrobe::default(),
            doors: Vec::new(),
            area: None,
            rides: None,
            uses: Vec::new(),
            calls: None,
            scares: Vec::new(),
            fails: None,
            aside: false,
            seat: None,
            playing: Playing::default(),
            hand: None,
            armed: None,
            tried: None,
            weapon: None,
            of: 0,
            exact: false,
            tries: 0,
            shots: 0,
            holding: mb_coop::Holding::default(),
            taken: false,
            back: mb_coop::Back::default(),
            lent: None,
            mute: false,
        }
    }

    /// Os movimentos do amigo no jogo dele, a partir de agora.
    pub fn ask(&mut self, what: &str) {
        self.doors = mb_coop::doors::read(what);
        self.area = super::area::read(what).or(self.area);
        self.rides = mb_coop::ride::Rider::read(what).map(|r| (r, mb_coop::ride::Told::read(what)));
        self.uses = mb_coop::busy::read(what);
        self.calls = mb_coop::scene_calls(what);
        self.scares = mb_coop::herd::read(what);
        self.fails = mb_coop::ends::read(what);
        self.lamp.lit = super::lamp::read(what);
        self.left_handed = what.split(' ').any(|p| p == LEFT_HANDED);
        let all = Heard::read(what, Instant::now());
        if !all.all.is_empty() {
            if all.lent.is_some() && all.lent != self.wanted.lent {
                self.playing.refit();
            }
            self.wanted = all;
        }
    }

    /// O que a sala já entregou a este corpo, para o registro das provas.
    pub fn about(&self) -> String {
        let crouched = self.pose.flags & super::CROUCHED != 0;
        let all = &self.wanted.all;
        format!("arma {:?}, agachado {crouched}, pede {all:?}", self.hand)
    }

    pub fn equip(&mut self, hand: &str) {
        self.hand = weapon::number(hand);
        (self.tried, self.tries) = (None, 0);
        self.playing.refit();
    }

    /// Para onde o cano dele aponta e com que força a outra mão o segura, no jogo dele.
    pub fn point(&mut self, values: &[f32]) {
        self.points = limbs::Points::read(values);
    }

    pub fn shoot(&mut self) {
        self.shots = (self.shots + 1).min(MOST_SHOTS);
    }

    pub fn fall(&mut self) {
        self.fell = Some(Instant::now());
    }

    /// Está caído no jogo dele?
    pub fn is_down(&self) -> bool {
        self.fell.is_some_and(|at| at.elapsed() < RISE)
    }

    /// Neste quadro um inimigo o tem preso: o jogo daqui move os dois. Nada da sala vai para o corpo, nem as mãos do headset.
    pub fn taken(&mut self, c: Object, all: &Tools, who: Object) {
        all.moves.think(c, who, true);
        self.taken = true;
    }

    pub fn is_taken(&self) -> bool {
        self.taken
    }

    /// Solto, ele volta ao que a sala diz a partir de onde o golpe o deixou.
    pub fn freed(&mut self, at: [f32; 3]) {
        if std::mem::take(&mut self.taken) {
            self.back.from(at, self.pose.at, Instant::now());
            self.playing = Playing::default();
        }
    }

    pub fn guide(&mut self, pose: Pose) {
        (self.pose, self.guided) = (pose, Some(Instant::now()));
    }

    /// Um quadro. `me` é quem joga aqui, que empresta os movimentos e o modelo das armas. Devolve
    /// o que falta fazer depois da animação.
    pub fn follow(
        &mut self,
        c: Object,
        all: &Tools,
        me: Object,
        who: Object,
        others: &[Object],
    ) -> Option<Job> {
        let body = some((all.body.body)(c, who))?;
        if std::mem::replace(&mut self.of, body.addr()) != body.addr() {
            // Um corpo novo nasce sem nada na mão e sem nada tocando.
            (self.armed, self.weapon, self.tried) = (None, None, None);
            self.playing = Playing::default();
        }
        let place = self.seat.unwrap_or(Pose {
            at: self.back.toward(self.pose.at, Instant::now()),
            ..self.pose
        });
        all.body.put(c, body, &place)?;
        let hidden = self.aside || self.guided.is_some_and(|at| at.elapsed() >= HIDE);
        if hidden != self.hidden {
            (all.body.draw)(c, body, !hidden);
            self.hidden = hidden;
        }
        all.moves.think(c, who, false);
        all.moves.complete(c, who);
        let down = (self.is_down()).then(|| Heard::read(moves::DOWN, Instant::now()));
        let wanted = down.as_ref().unwrap_or(&self.wanted);
        // Falta-lhe um movimento: ele deve estar usando uma peça do cenário, e é ela que o tem.
        let now = Instant::now();
        let asked = self.lent.is_some_and(|at| now - at < ASK_AGAIN);
        if !asked && !all.moves.knows(c, who, wanted) {
            self.lent = Some(now);
            self.playing.refit();
        }
        let uses = self.lent.is_some_and(|at| now - at < LENT);
        let pieces = all.pieces.as_ref().ok();
        let scene = || {
            // Ele disse o arquivo: é o de um inimigo ou de uma peça, e um só. Sem dizer (versão antiga), valem as peças perto dele.
            let exact = wanted.lent.and_then(|file| {
                let foes = others.iter().filter_map(|o| all.moves.lends(c, *o));
                let is = |bank: &Object| all.moves.file(c, *bank) == Some(file);
                let found = foes.into_iter().find(is);
                found.or_else(|| pieces?.all_banks(c, place.at).into_iter().find(is))
            });
            match exact {
                Some(bank) => vec![bank],
                None if uses => pieces.map_or_else(Vec::new, |p| p.banks(c, place.at)),
                None => Vec::new(),
            }
        };
        let banks = || {
            let mut banks = all.weapon.banks(c, me, body, self.hand);
            // O que alguém empresta a quem joga aqui tem o mesmo número, e tomaria o lugar.
            banks.not.extend(all.moves.lent_bank(c, me));
            banks.scene = scene();
            banks
        };
        let crouched = self.pose.flags & super::CROUCHED != 0;
        let lacks = (all.moves).mirror(c, [who, me], &mut self.playing, wanted, banks, crouched);
        for m in lacks {
            let (bank, id, hand) = (m.bank, m.id, self.hand);
            super::tell(&format!(
                "falta o movimento {bank}.{id} do amigo (camada {}, arma {hand:?})",
                m.layer
            ));
        }
        self.arm(c, all, me, body);
        if let Ok(calls) = &all.dress {
            self.clothes.follow(c, calls, who);
        }
        if let Ok(lamps) = &all.lamp
            && lamps.follow(c, who, &mut self.lamp, !hidden).is_some()
        {
            super::tell(&format!("lanterna do amigo: {}", self.lamp.lit));
        }
        if self.shots > 0 && !hidden {
            self.shots -= 1;
            self.fire(c, all, me, body);
        }
        if hidden {
            return None;
        }
        let aims = self.pose.flags & super::AIMING != 0;
        Some(Job {
            code: 0,
            body: all.body.spot(c, who)?,
            pose: if down.is_some() {
                Pose {
                    body: None,
                    ..self.pose
                }
            } else {
                self.pose
            },
            aims: aims && down.is_none() && self.armed.is_some_and(weapon::is_gun),
            weapon: self.weapon.map(std::ptr::with_exposed_provenance_mut),
            left_handed: self.left_handed,
            points: self.points,
        })
    }

    /// Põe na mão dele a arma que ele tem no jogo dele.
    fn arm(&mut self, c: Object, all: &Tools, me: Object, body: Object) {
        let waited = self.tried.is_none_or(|at| at.elapsed() >= AGAIN);
        let better = self.armed.is_some() && !self.exact && self.tries < TRIES;
        if !waited || self.hand == self.armed && !better {
            return;
        }
        self.tried = Some(Instant::now());
        self.tries += 1;
        self.weapon = None;
        let Some(id) = self.hand else {
            all.weapon.drop(c, body);
            self.armed = None;
            return;
        };
        let Some(given) = all.weapon.give(c, me, body, id) else {
            self.armed = None;
            return;
        };
        self.weapon = Some(given.spot.expose_provenance());
        // Os movimentos desta arma chegam com o molde dela.
        if given.exact && !self.exact {
            self.playing.refit();
        }
        self.exact = given.exact;
        self.armed = Some(id);
        if !given.exact && self.tries == TRIES {
            super::tell(&format!(
                "a arma {id} do amigo não carregou: fica outra no lugar"
            ));
        }
    }

    fn fire(&mut self, c: Object, all: &Tools, me: Object, body: Object) -> Option<()> {
        let [heard, seen] = all.weapon.fire(c, me, body, self.armed?)?;
        if (heard, seen) != (true, true) && !std::mem::replace(&mut self.mute, true) {
            super::tell(&format!("tiro do amigo: som {heard}, clarão {seen}"));
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everyone_who_joins_is_a_policeman() {
        assert_eq!(sheet(""), LOOKS[0].2);
        assert_eq!(sheet("mod:x"), LOOKS[0].2);
        assert_eq!(sheet("policial-passageiro"), LOOKS[1].2);
        assert_eq!(clothes("leon"), Some(HERO));
        assert_eq!(clothes("policial-passageiro"), Some(200_036));
        // Em VR, nenhuma roupa tapa a vista.
        for (.., kind) in LOOKS {
            assert!(hat(from_inside(kind)).is_some());
        }
        assert_eq!((from_inside(HERO), hat(HERO)), (HERO, None));
        assert_eq!((clothes(""), clothes("mod:x")), (None, None));
    }

    #[test]
    fn a_body_keeps_the_last_moves_it_understood() {
        let mut b = Body::new(Pose::default());
        assert_eq!(moves::write(&[b.wanted.all[0].what]), moves::STANDING);
        b.ask("0:1.2.0.0.0");
        b.ask("não entendo");
        assert_eq!(b.wanted.all[0].what.id, 2);
        b.fall();
        assert!(b.is_down());
        b.fell = Instant::now().checked_sub(RISE);
        assert!(!b.is_down(), "a sala parou de dizer que caiu");
        assert_eq!(b.wanted.all[0].what.id, 2, "e volta ao que o amigo faz");
        b.equip("wp4100");
        assert_eq!(b.hand, Some(4100));
        (0..9).for_each(|_| b.shoot());
        assert_eq!(b.shots, MOST_SHOTS, "sem uma rajada atrasada");
    }

    #[test]
    fn a_left_handed_friend_says_so() {
        let mut b = Body::new(Pose::default());
        b.ask(&format!("0:1.2.0.0.0 {}", left_handed()));
        assert!(b.left_handed);
        b.ask("0:1.2.0.0.0");
        assert!(!b.left_handed);
    }

    #[test]
    fn looking_up_is_positive() {
        let half = 15f32.to_radians();
        let tilted = up([half.sin(), 0.0, 0.0, half.cos()]).unwrap();
        assert!((tilted - 30.0).abs() < 1e-3, "{tilted}");
        assert_eq!(up([0.0; 4]), None);
    }

    #[test]
    fn a_kind_names_its_sheet() {
        let sheet = sheet_of("ch1_c0z0");
        assert_eq!(sheet.as_deref(), Some("chainsaw.Ch1c0z0SpawnParam"));
        assert_eq!(sheet_of("ch1_c0z0.X"), None);
        assert_eq!(sheet_of("Invalid"), None);
    }
}

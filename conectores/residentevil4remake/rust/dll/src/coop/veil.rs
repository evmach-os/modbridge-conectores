//! Quem o jogo de quem hospeda não tem some por inteiro aqui, sem morrer e sem que a história note: o corpo não se desenha nem atualiza, não
//! ocupa lugar, não acerta e não é acertado. Tudo volta com o valor que tinha. O save de um inimigo (`chainsaw.CharacterBackup`) guarda a vida,
//! o lugar e as peças, e nada do que se troca aqui.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::{Duration, Instant};

use mb_coop::Kept;
use mb_coop::turns::{Load, Sweep};
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{Four, function, some};

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type GetStatic = extern "system-unwind" fn(Object) -> Object;
type Is = extern "system-unwind" fn(Object, Object) -> bool;
type Has = extern "system-unwind" fn(Object, Object, i32) -> bool;
type Set = extern "system-unwind" fn(Object, Object, bool);
type Number = extern "system-unwind" fn(Object, Object) -> i32;
type Where = extern "system-unwind" fn(*mut Four, Object, Object) -> *mut Four;

const MANAGER: &str = "chainsaw.CharacterManager";
const SHEET: &str = "chainsaw.CharacterSpawnParam";
const WHO: &str = "chainsaw.CharacterContext";
const BODY: &str = "chainsaw.CharacterBodyUpdater";
const HIT: &str = "chainsaw.HitController";
/// Os chefes, por `chainsaw.CharacterKindID`: a luta é uma cena da história, e nenhum deles se esconde.
const BOSSES: &[i32] = &[
    200_006, 200_007, 200_011, 200_013, 200_015, 200_017, 200_018, 200_019, 200_020, 200_021,
    200_023, 200_024, 200_025, 200_026, 200_027, 200_028, 200_029,
];
/// Para cada lado do meio da tela. O do headset é mais largo que o do monitor.
const VIEW_DEG: f32 = 70.0;
/// Fora da leitura por este tempo, o corpo não volta mais.
const GONE: Duration = Duration::from_secs(120);
/// Perguntar se ele está numa cena custa: vale por este tempo.
const ASKED: Duration = Duration::from_millis(500);

/// Uma chave de ligar e desligar: de que objeto, como se lê e como se troca.
struct Switch {
    of: Piece,
    name: &'static str,
    get: Is,
    set: Set,
    /// O valor de quem está escondido.
    hidden: bool,
}

#[derive(Clone, Copy, Debug)]
enum Piece {
    Body,
    Head,
    Weapon,
    Life,
    Blows,
    Shapes,
    Bulk,
}

pub struct Calls {
    all: GetStatic,
    ready: Has,
    active: Has,
    /// Todas as áreas que o jogo conhece, e o que se sabe delas.
    stages: Vec<i32>,
    seen: RefCell<Sweep>,
    sheet: Get,
    home: Number,
    here: Number,
    kind: Number,
    jacked: Is,
    body: Get,
    head: Get,
    points: Get,
    updater: Get,
    blows: Get,
    bulk: Get,
    shapes: Get,
    weapon: Get,
    camera: Get,
    looks: Where,
    switches: Vec<Switch>,
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        const THING: &str = "via.GameObject";
        const SOLID: &str = "via.physics.CollidableBase";
        let stages = types.constants("chainsaw.StageID").into_iter();
        let mut stages: Vec<_> = stages.map(|(_, n)| n as i32).filter(|n| *n > 0).collect();
        stages.sort_unstable();
        stages.dedup();
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            let switch = |of, class, name: &'static str, hidden| -> Result<Switch, String> {
                Ok(Switch {
                    of,
                    name,
                    get: function(types, class, &format!("get_{name}"), &[])?,
                    set: function(types, class, &format!("set_{name}"), &[])?,
                    hidden,
                })
            };
            Ok(Self {
                all: function(types, MANAGER, "get_Instance", &[])?,
                ready: function(types, MANAGER, "isReady", &[])?,
                active: function(types, MANAGER, "isActive", &[])?,
                stages,
                seen: RefCell::default(),
                sheet: function(types, WHO, "get_CharacterSpawnParam", &[])?,
                home: function(types, SHEET, "get_StageID", &[])?,
                here: function(types, WHO, "get_CurrentStageID", &[])?,
                kind: function(types, WHO, "get_KindID", &[])?,
                jacked: function(types, WHO, "get_TargetJacked", &[])?,
                body: function(types, WHO, "get_BodyGameObject", &[])?,
                head: function(types, WHO, "get_HeadGameObject", &[])?,
                points: function(types, WHO, "get_HitPoint", &[])?,
                updater: function(types, WHO, "get_BodyUpdater", &[])?,
                blows: function(types, BODY, "get_HitController", &[])?,
                bulk: function(types, BODY, "get_CharacterController", &[])?,
                shapes: function(types, HIT, "get_RequestSetCollider", &[])?,
                weapon: function(types, HIT, "get_WeaponGameObject", &[])?,
                camera: function(types, WHO, "get_CameraController", &[])?,
                looks: function(
                    types,
                    "chainsaw.MainCameraController",
                    "get_CameraRotation",
                    &[],
                )?,
                switches: vec![
                    switch(Piece::Life, "chainsaw.HitPoint", "Invincible", true)?,
                    switch(Piece::Weapon, THING, "DrawSelf", false)?,
                    switch(Piece::Body, THING, "DrawSelf", false)?,
                    switch(Piece::Blows, "via.Behavior", "Enabled", false)?,
                    switch(Piece::Shapes, SOLID, "Enabled", false)?,
                    switch(Piece::Bulk, SOLID, "Enabled", false)?,
                    switch(Piece::Head, THING, "UpdateSelf", false)?,
                    switch(Piece::Body, THING, "UpdateSelf", false)?,
                ],
            })
        }
    }

    /// Um pedaço da volta por todas as áreas: a cada quadro, com a sala aberta.
    pub fn look(&self, c: Object) {
        let Some(all) = some((self.all)(c)) else {
            _ = self.seen.take();
            return;
        };
        let ask = |stage| match (self.ready)(c, all, stage) {
            // Um inimigo só nasce com as duas verdadeiras.
            true if (self.active)(c, all, stage) => Load::Open,
            true => Load::Coming,
            false => Load::Closed,
        };
        self.seen.borrow_mut().step(&self.stages, ask);
    }

    /// As áreas com os inimigos no mundo, e as que ainda chegam. `None` = a primeira volta ainda não acabou.
    pub fn places(&self) -> Option<[Vec<String>; 2]> {
        let seen = self.seen.borrow();
        let of = |state| {
            let all = seen.known.iter().filter(move |(_, s)| *s == state);
            all.map(|(stage, _)| stage.to_string()).collect()
        };
        seen.whole.then(|| [Load::Open, Load::Coming].map(of))
    }

    /// A área que faz este inimigo nascer. O que anda até outra continua sendo dela.
    pub fn home(&self, c: Object, who: Object) -> String {
        let sheet = some((self.sheet)(c, who));
        let home = sheet.map(|s| (self.home)(c, s)).filter(|s| *s > 0);
        home.unwrap_or_else(|| (self.here)(c, who)).to_string()
    }

    pub fn is_boss(&self, c: Object, who: Object) -> bool {
        BOSSES.contains(&(self.kind)(c, who))
    }

    /// Está preso a alguém, num golpe?
    pub fn is_held(&self, c: Object, who: Object) -> bool {
        (self.jacked)(c, who)
    }

    /// O giro da câmera de quem joga no monitor.
    pub fn looking(&self, c: Object, me: Object) -> Option<[f32; 4]> {
        let camera = some((self.camera)(c, me))?;
        let mut turn = Four([0.0; 4]);
        (self.looks)(&mut turn, c, camera);
        Some(turn.0)
    }

    fn piece(&self, c: Object, who: Object, of: Piece) -> Option<Object> {
        let blows = || some((self.blows)(c, some((self.updater)(c, who))?));
        some(match of {
            Piece::Body => (self.body)(c, who),
            Piece::Head => (self.head)(c, who),
            Piece::Life => (self.points)(c, who),
            Piece::Blows => blows()?,
            Piece::Shapes => (self.shapes)(c, blows()?),
            Piece::Weapon => (self.weapon)(c, blows()?),
            Piece::Bulk => (self.bulk)(c, some((self.updater)(c, who))?),
        })
    }
}

/// Quem está escondido, e como cada chave dele estava.
struct Held {
    body: usize,
    before: Vec<Kept>,
    /// Falso: tem de voltar, assim que for lido.
    on: bool,
    unseen: Option<Instant>,
    /// As chaves já foram trocadas neste corpo, e quais delas o jogo já religou sozinho: cada uma vai uma vez para o registro.
    done: bool,
    relit: u32,
}

#[derive(Default)]
pub struct Veils {
    all: HashMap<u32, Held>,
    acting: RefCell<HashMap<u32, (Instant, bool)>>,
}

impl Veils {
    pub fn set(&mut self, id: u32, on: bool) {
        match self.all.get_mut(&id) {
            Some(held) => held.on = on,
            None if on => {
                let held = Held {
                    body: 0,
                    before: Vec::new(),
                    on,
                    unseen: None,
                    done: false,
                    relit: 0,
                };
                self.all.insert(id, held);
            }
            None => {}
        }
    }

    pub fn is_idle(&self) -> bool {
        self.all.is_empty()
    }

    /// Fim da sala: todos têm de voltar.
    pub fn end(&mut self) {
        self.all.values_mut().for_each(|h| h.on = false);
        self.acting.get_mut().clear();
    }

    /// Uma cena está com ele? A resposta vale por meio segundo.
    pub fn acts(&self, id: u32, ask: impl FnOnce() -> bool) -> bool {
        let mut known = self.acting.borrow_mut();
        known.retain(|_, (at, _)| at.elapsed() < ASKED);
        known.entry(id).or_insert_with(|| (Instant::now(), ask())).1
    }

    /// Esconde quem falta e devolve quem já pode voltar. O jogo troca algumas chaves sozinho: vem a cada quadro.
    pub fn step(&mut self, c: Object, calls: &Calls, all: &[(u32, Object)]) {
        self.all.retain(|id, held| {
            let who = all.iter().find(|(code, _)| code == id).map(|(_, who)| *who);
            let body = who.and_then(|who| some((calls.body)(c, who)));
            let Some((who, body)) = who.zip(body) else {
                let since = *held.unseen.get_or_insert_with(Instant::now);
                return since.elapsed() < GONE;
            };
            held.unseen = None;
            // Um corpo novo, como o de um save carregado, nasce com tudo ligado.
            if held.body != body.addr() {
                if !held.on {
                    return false;
                }
                // Ainda nascendo, ou à espera: fora do mundo, ninguém o vê, e é o jogo quem mexe nas chaves dele.
                if (calls.here)(c, who) <= 0 {
                    return true;
                }
                (held.body, held.done, held.relit) = (body.addr(), false, 0);
                held.before = vec![Kept::default(); calls.switches.len()];
            }
            let on = held.on;
            let (again, relit) = (on && held.done, Cell::new(held.relit));
            let each = calls.switches.iter().zip(&mut held.before).enumerate();
            let put = |(i, (s, before)): (usize, (&Switch, &mut Kept))| {
                let Some(piece) = calls.piece(c, who, s.of) else {
                    return;
                };
                let now = (s.get)(c, piece);
                let (change, right) = if on {
                    (before.hide(now, s.hidden), s.hidden)
                } else {
                    let right = before.back().unwrap_or(now);
                    (now != right, right)
                };
                if change {
                    (s.set)(c, piece, right);
                    if again && relit.get() & 1 << i == 0 {
                        relit.set(relit.get() | 1 << i);
                        let (of, name) = (s.of, s.name);
                        super::tell(&format!(
                            "escondido {id:#010x}: o jogo religou {of:?}.{name}"
                        ));
                    }
                }
            };
            // A ordem inversa: o corpo volta a atualizar primeiro, e a vida só volta a cair no fim.
            if on {
                each.for_each(put);
            } else {
                each.rev().for_each(put);
            }
            let relit = relit.get();
            (held.done, held.relit) = (on, relit);
            on
        });
    }
}

/// `at` está para onde a câmera olha? A frente dela é −Z.
pub fn in_view(eye: [f32; 3], [x, y, z, w]: [f32; 4], at: [f32; 3]) -> bool {
    let ahead = [-2.0 * (x * z + w * y), 2.0 * (x * x + y * y) - 1.0];
    let to = [at[0] - eye[0], at[2] - eye[2]];
    let length = ahead[0].hypot(ahead[1]) * to[0].hypot(to[1]);
    // Em cima dele, ou olhando reto para o chão, não há como dizer.
    length < 0.01 || (ahead[0] * to[0] + ahead[1] * to[1]) / length > VIEW_DEG.to_radians().cos()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_is_ahead_is_in_view_and_who_is_behind_is_not() {
        let straight = [0.0, 0.0, 0.0, 1.0];
        assert!(in_view([0.0; 3], straight, [0.0, 0.0, -30.0]));
        assert!(in_view([0.0; 3], straight, [20.0, 5.0, -30.0]));
        assert!(!in_view([0.0; 3], straight, [0.0, 0.0, 30.0]));
        assert!(!in_view([0.0; 3], straight, [30.0, 0.0, 0.0]));
        // Virada um quarto de volta, a frente é −X.
        let half = std::f32::consts::FRAC_1_SQRT_2;
        let left = [0.0, half, 0.0, half];
        assert!(in_view([0.0; 3], left, [-30.0, 0.0, 0.0]));
        assert!(!in_view([0.0; 3], left, [30.0, 0.0, 0.0]));
    }

    #[test]
    fn who_has_to_return_waits_to_be_read() {
        let mut veils = Veils::default();
        veils.set(5, false);
        assert!(
            veils.is_idle(),
            "quem não está escondido não tem o que devolver"
        );
        veils.set(5, true);
        veils.end();
        assert!(!veils.is_idle());
        assert!(!veils.all[&5].on);
    }
}

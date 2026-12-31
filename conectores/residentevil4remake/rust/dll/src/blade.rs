//! A faca na mão: apara o golpe que vem, finaliza quem está no chão e mata pelas costas. As contas do movimento são do
//! [`mb_vr_hands::deflect`]; quem diz se há golpe a caminho, se é a hora certa e quem pode ser morto é o jogo, e quem apara e mata são
//! as funções dele, com o desgaste da faca.
//!
//! | O jogo | O que é |
//! | --- | --- |
//! | `ParryInfo.IsEnable` | há um golpe que se pode aparar, e de quem |
//! | `ParryInfo.JustTiming` | aparado agora, é o perfeito |
//! | `EnemyBaseContext.ActionState.Category` | que inimigo começou a atacar, de qualquer tipo, antes de o golpe poder ser aparado |
//! | `requestReserveParry` | o mesmo pedido do botão |
//! | `TargetSelector.CurrentTargetType` | quem está ao alcance pode ser finalizado ou morto pelas costas |
//! | `requestKnifeFatal` | confere de novo e faz |

use std::time::Instant;

use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::joints::Joints;
use mb_re_types::list;
use mb_re_types::name::number;
use mb_re_types::object::{function, some};
use mb_vr::HandInput;
use mb_vr::hands::WorldView;
use mb_vr::math::{Pose, Quat, Vec3};
use mb_vr_hands::deflect::{Blade, Blow, Deflect, Meets, Stab, Stabs};

use crate::camera::AXES;
use crate::player::Player;

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Is = extern "system-unwind" fn(Object, Object) -> bool;
type Number = extern "system-unwind" fn(Object, Object) -> i32;
type Do = extern "system-unwind" fn(Object, Object);

/// Do punho à ponta, em metros.
const LENGTH: f32 = 0.3;
/// O golpe acerta o peito, a partir da cabeça.
const CHEST: Vec3 = Vec3::new(0.0, -0.25, 0.0);
/// A que distância do caminho a lâmina o encontra: só se sabe a mão de quem golpeia, e não a arma dela.
const WIDTH: f32 = 0.25;
/// Mais longe que isto não é a mão de quem golpeia.
const FAR: f32 = 4.0;
/// `chainsaw.PlayerTargetSelector.TargetType`: finalizar com a faca, pelas costas, e a cravada em quem está preso.
const FINISH: i32 = 32 | 64 | 1024;
/// `chainsaw.character.ActionCategory`: atacar.
const ATTACK: i32 = 1;
/// Até onde o ataque de alguém é com a pessoa, em metros, e o quanto ele está virado para ela (cosseno).
const NEAR: f32 = 3.0;
const FACING: f32 = 0.6;
/// Do quadril à cabeça de quem ataca, a partir dos pés.
const BODY: [f32; 2] = [0.8, 1.6];

pub struct Knife {
    parry: Option<ParryCalls>,
    ahead: Option<Ahead>,
    finish: Option<Finish>,
}

struct ParryCalls {
    head_updater: Get,
    sign: Get,
    info: Get,
    coming: Is,
    just: Is,
    owner: Get,
    transform: Get,
    request: Do,
    joints: Joints,
    /// Só para as provas: o que o jogo sabe do golpe antes de oferecer.
    #[cfg(debug_assertions)]
    asked: [Is; 3],
    #[cfg(debug_assertions)]
    foes: watch::Foes,
}

/// Quem está perto e começou a atacar.
struct Ahead {
    manager: extern "system-unwind" fn(Object) -> Object,
    all: Get,
    state: Get,
    category: Number,
    object: Get,
    transform: Get,
    joints: Joints,
}

struct Finish {
    head_updater: Get,
    selector: Get,
    kind: Number,
    finish: Is,
}

/// O que se lembra de um quadro para o outro.
#[derive(Default)]
pub struct State {
    deflect: Deflect,
    stabs: Stabs,
    /// De quem é o golpe de agora, e que golpe é.
    from: Option<usize>,
    count: u64,
    /// Vem um golpe, ou alguém começou a atacar, e a mão se move contra ele: ela defende, não golpeia.
    pub defending: bool,
    /// O jogo já avisou do golpe?
    pub warned: bool,
    /// O botão de defesa espera o aparar perfeito: apertado antes, o jogo não abre a hora certa.
    pub waiting: bool,
    #[cfg(debug_assertions)]
    noted: Option<(u64, bool)>,
    #[cfg(debug_assertions)]
    noted_defending: bool,
}

/// O que a faca fez.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Did {
    Met(Meets),
    Finished,
}

impl ParryCalls {
    fn find(types: &Db) -> Result<Self, String> {
        const HEAD: &str = "chainsaw.PlayerHeadUpdater";
        const SIGN: &str = "chainsaw.PlayerHeadActionSign";
        const INFO: &str = "chainsaw.PlayerHeadActionSign.Info";
        const PARRY: &str = "chainsaw.PlayerHeadActionSign.Parry";
        // SAFETY: as assinaturas são as do motor para estas funções.
        unsafe {
            Ok(Self {
                head_updater: function(types, "chainsaw.CharacterContext", "get_HeadUpdater", &[])?,
                sign: function(types, HEAD, "get_ActionSignDriver", &[])?,
                info: function(types, SIGN, "get_ParryInfo", &[])?,
                coming: function(types, INFO, "get_IsEnable", &[])?,
                just: function(types, INFO, "get_JustTiming", &[])?,
                owner: function(types, PARRY, "get_ParryOwnerGameObject", &[])?,
                transform: function(types, "via.GameObject", "get_Transform", &[])?,
                request: function(types, SIGN, "requestReserveParry", &[])?,
                joints: Joints::find(types)?,
                #[cfg(debug_assertions)]
                asked: [
                    function(types, INFO, "get_RequestEnable", &[])?,
                    function(types, INFO, "get_IsNormalActionSign", &[])?,
                    function(types, INFO, "get_IsLargeActionSign", &[])?,
                ],
                #[cfg(debug_assertions)]
                foes: watch::Foes::find(types)?,
            })
        }
    }

    /// Só para as provas: o que o jogo sabe do golpe, e o movimento de quem golpeia. Anota quando muda, também sem a faca na mão.
    #[cfg(debug_assertions)]
    fn watch(
        &self,
        player: &Player,
        held: bool,
        moving: Option<f32>,
        seen: impl Fn(Vec3) -> Vec3,
    ) -> Option<()> {
        #[derive(Default)]
        struct Last(Option<Instant>, [bool; 5], bool, Vec<(usize, String)>);
        static LAST: std::sync::Mutex<Last> =
            std::sync::Mutex::new(Last(None, [false; 5], false, Vec::new()));
        let c = player.context;
        let sign = some((self.sign)(c, some((self.head_updater)(c, player.who))?))?;
        let info = some((self.info)(c, sign))?;
        let [asks, normal, large] = self.asked.map(|f| f(c, info));
        let now = [
            asks,
            normal,
            large,
            (self.coming)(c, info),
            (self.just)(c, info),
        ];
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let t = last.0.get_or_insert_with(Instant::now).elapsed();
        let t = t.as_secs_f32();
        let foes = self.foes.doing(c);
        let started: Vec<_> = foes
            .iter()
            .filter(|(who, what, _)| !last.3.contains(&(*who, what.clone())))
            .collect();
        for (who, what, frame) in started {
            crate::carry::note(format!(
                "em {t:.3} inimigo {who:x} começou {what} no quadro {frame:.1}, rumo {:.2?}",
                self.foes.place(c, *who).map(&seen).map(|at| [at.x, at.z])
            ));
        }
        if (last.1, last.2) != (now, held) {
            (last.1, last.2) = (now, held);
            crate::carry::note(format!(
                "em {t:.3} aviso [pede, comum, grande, vale, hora] {now:?}, faca {held}, movimento há {moving:?}, inimigos {foes:x?}"
            ));
        }
        static MOVED: std::sync::Mutex<bool> = std::sync::Mutex::new(false);
        let mut moved = MOVED.lock().unwrap_or_else(|e| e.into_inner());
        if *moved != moving.is_some() {
            *moved = moving.is_some();
            crate::carry::note(format!("em {t:.3} movimento da faca: {}", moving.is_some()));
        }
        last.3 = foes.into_iter().map(|(who, what, _)| (who, what)).collect();
        Some(())
    }

    /// O golpe que o jogo diz que se pode aparar agora: de quem, de onde vem (no mundo), e se é a hora certa.
    fn coming(&self, player: &Player, head: Vec3) -> Option<(Object, usize, Vec3, bool)> {
        let context = player.context;
        let updater = some((self.head_updater)(context, player.who))?;
        let sign = some((self.sign)(context, updater))?;
        let info = some((self.info)(context, sign))?;
        if !(self.coming)(context, info) {
            return None;
        }
        let owner = some((self.owner)(context, info))?;
        let body = some((self.transform)(context, owner))?;
        // A mão mais perto da pessoa é a que golpeia. Um bicho sem mãos golpeia do corpo.
        let hands = [number("L_Hand"), number("R_Hand")];
        let hands = hands.map(|n| {
            let joint = self.joints.of(context, body, &[n])?;
            let [x, y, z] = self.joints.world(context, joint[0]).position;
            Some(Vec3::new(x, y, z))
        });
        let near = (hands.into_iter().flatten())
            .filter(|at| at.distance(head) < FAR)
            .min_by(|a, b| a.distance(head).total_cmp(&b.distance(head)));
        let from = near.unwrap_or_else(|| {
            let [x, y, z] = self.joints.whole(context, body).position;
            Vec3::new(x, y + 1.0, z)
        });
        Some((sign, owner.addr(), from, (self.just)(context, info)))
    }
}

impl Finish {
    fn find(types: &Db) -> Result<Self, String> {
        const HEAD: &str = "chainsaw.PlayerHeadUpdater";
        // SAFETY: as assinaturas são as do motor para estas funções.
        unsafe {
            Ok(Self {
                head_updater: function(types, "chainsaw.CharacterContext", "get_HeadUpdater", &[])?,
                selector: function(types, HEAD, "get_TargetSelectorDriver", &[])?,
                kind: function(
                    types,
                    "chainsaw.PlayerTargetSelector",
                    "get_CurrentTargetType",
                    &[],
                )?,
                finish: function(types, HEAD, "requestKnifeFatal", &[])?,
            })
        }
    }

    /// Finaliza quem está ao alcance. `false` = o jogo não oferece ninguém, e a cravada é um golpe comum.
    fn apply(&self, player: &Player) -> bool {
        let context = player.context;
        let Some(updater) = some((self.head_updater)(context, player.who)) else {
            return false;
        };
        let selector = some((self.selector)(context, updater));
        let offered = selector.is_some_and(|s| (self.kind)(context, s) & FINISH != 0);
        offered && (self.finish)(context, updater)
    }
}

impl Ahead {
    fn find(types: &Db) -> Result<Self, String> {
        const MANAGER: &str = "chainsaw.CharacterManager";
        const CONTEXT: &str = "chainsaw.CharacterContext";
        const STATE: &str = "chainsaw.EnemyActionStateInfo";
        // SAFETY: as assinaturas são as do motor para estas funções.
        unsafe {
            Ok(Self {
                manager: function(types, MANAGER, "get_Instance", &[])?,
                all: function(types, MANAGER, "get_EnemyContextList", &[])?,
                state: function(types, "chainsaw.EnemyBaseContext", "get_ActionState", &[])?,
                category: function(types, STATE, "get_Category", &[])?,
                object: function(types, CONTEXT, "get_BodyGameObject", &[])?,
                transform: function(types, "via.GameObject", "get_Transform", &[])?,
                joints: Joints::find(types)?,
            })
        }
    }

    /// Os pés do mais perto que ataca a pessoa, no mundo.
    fn attacker(&self, c: Object, head: Vec3) -> Option<Vec3> {
        let all = some((self.all)(c, some((self.manager)(c))?))?;
        let attacks = |who: Object| {
            let state = some((self.state)(c, who))?;
            if (self.category)(c, state) != ATTACK {
                return None;
            }
            let body = some((self.transform)(c, some((self.object)(c, who))?))?;
            let place = self.joints.whole(c, body);
            let [x, y, z] = place.position;
            let [a, b, d, w] = place.rotation;
            // Os personagens olham para +Z.
            let front = Quat::new(a, b, d, w).rotate(Vec3::new(0.0, 0.0, 1.0));
            let feet = Vec3::new(x, y, z);
            targets(feet, front, head).map(|far| (far, feet))
        };
        let near = list::objects(all).into_iter().filter_map(attacks);
        near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, at)| at)
    }
}

/// A que distância está quem ataca, se é com a pessoa.
fn targets(feet: Vec3, front: Vec3, head: Vec3) -> Option<f32> {
    let flat = |v: Vec3| Vec3::new(v.x, 0.0, v.z);
    let to = flat(head - feet);
    let far = to.length();
    let facing = flat(front).normalized()?.dot(to) > FACING * far;
    (far < NEAR && facing && (head.y - feet.y).abs() < NEAR).then_some(far)
}

impl State {
    /// A faca acabou de começar um movimento que ainda pode ser o aparar perfeito?
    pub fn moving(&self) -> bool {
        self.deflect.moving().is_some()
    }

    /// O número do golpe: outro dono, ou uma pausa, é outro golpe.
    fn blow(&mut self, owner: Option<usize>) -> u64 {
        if owner.is_some() && owner != self.from {
            self.count += 1;
        }
        self.from = owner;
        self.count
    }
}

impl Knife {
    pub fn find(types: &Db) -> Self {
        let miss = |what: &str, e: String| crate::arms::tell(&format!("sem {what}: {e}"));
        let parry = ParryCalls::find(types).map_err(|e| miss("aparar com a faca", e));
        let finish = Finish::find(types).map_err(|e| miss("a cravada da faca", e));
        let ahead = Ahead::find(types).map_err(|e| miss("a defesa antecipada", e));
        Self {
            parry: parry.ok(),
            ahead: ahead.ok(),
            finish: finish.ok(),
        }
    }

    /// Uma vez por quadro. `hand` = a mão com a faca, se ela está empunhada, e se a pegada está virada.
    pub fn step(
        &self,
        now: Instant,
        player: &Player,
        view: &WorldView,
        head: Pose,
        hand: Option<(&HandInput, bool)>,
        state: &mut State,
    ) -> Option<Did> {
        let blade = hand.and_then(|(h, reversed)| Blade::held(h, head.position, LENGTH, reversed));
        let stab = (state.stabs).step(now, blade, head.rotation.rotate(Vec3::FORWARD));
        let calls = self.parry.as_ref();
        #[cfg(debug_assertions)]
        {
            _ = calls.and_then(|c| {
                c.watch(player, blade.is_some(), state.deflect.moving(), |at| {
                    view.seen(at, &AXES) - head.position
                })
            });
        }
        let coming = calls.filter(|_| blade.is_some()).and_then(|c| {
            let at = view.place(head, &AXES).position;
            Some((c, c.coming(player, at)?))
        });
        let id = state.blow(coming.map(|(_, (_, owner, ..))| owner));
        #[cfg(debug_assertions)]
        {
            let seen = coming.map(|(_, (_, _, from, just))| (id, just, view.seen(from, &AXES)));
            let new = seen.map(|(id, just, _)| (id, just));
            if state.noted != new {
                state.noted = new;
                crate::carry::note(format!("golpe a caminho: {seen:?}"));
            }
        }
        let blow = coming.map(|(_, (_, _, from, just))| Blow {
            id,
            from: view.seen(from, &AXES) - head.position,
            to: CHEST,
            width: WIDTH,
            window: just.then_some((0.0, 0.0)),
        });
        // Depois da hora certa o jogo já não aceita o perfeito.
        state.deflect.slack.late = 0.0;
        let met = state.deflect.step(now, blade, blow.as_slice());
        state.warned = coming.is_some();
        // Antes do aviso, quem está atacando a pessoa.
        let ahead = self.ahead.as_ref();
        let ahead = ahead.filter(|_| state.moving() && !state.warned);
        let at = view.place(head, &AXES).position;
        let feet = ahead.and_then(|a| a.attacker(player.context, at));
        let against = blade.zip(feet).is_some_and(|(blade, feet)| {
            let part = |y| view.seen(feet + Vec3::new(0.0, y, 0.0), &AXES) - head.position;
            (state.deflect).defends(blade, (part(BODY[0]), part(BODY[1])))
        });
        state.defending = state.moving() && (state.warned || against);
        state.waiting = (state.warned || against) && state.deflect.waits(blow.as_slice());
        #[cfg(debug_assertions)]
        if state.noted_defending != state.defending {
            state.noted_defending = state.defending;
            crate::carry::note(format!(
                "defende: {}, aviso {}, o botão espera {}",
                state.defending, state.warned, state.waiting
            ));
        }
        if let Some(((calls, (sign, ..)), (_, how))) = coming.zip(met) {
            (calls.request)(player.context, sign);
            return Some(Did::Met(how));
        }
        let finish = self.finish.as_ref().zip(stab);
        let done = finish.is_some_and(|(f, _): (_, Stab)| f.apply(player));
        done.then_some(Did::Finished)
    }
}

/// Para a conferência das assinaturas: aqui a falta de uma parte é um erro.
#[cfg(test)]
pub fn check(types: &Db) -> Result<(), String> {
    ParryCalls::find(types)?;
    Ahead::find(types)?;
    Finish::find(types).map(drop)
}

/// Só para as provas: que movimento cada inimigo faz.
#[cfg(debug_assertions)]
mod watch {
    use super::{Db, Get, Joints, Object, Vec3, function, some};
    use mb_re_types::{layers, list};

    pub struct Foes {
        manager: extern "system-unwind" fn(Object) -> Object,
        all: Get,
        updater: Get,
        motion: Get,
        state: Get,
        category: extern "system-unwind" fn(Object, Object) -> i32,
        layers: layers::Calls,
        object: Get,
        transform: Get,
        joints: Joints,
    }

    impl Foes {
        pub fn find(types: &Db) -> Result<Self, String> {
            const MANAGER: &str = "chainsaw.CharacterManager";
            // SAFETY: as assinaturas são as do motor para estas funções.
            unsafe {
                Ok(Self {
                    manager: function(types, MANAGER, "get_Instance", &[])?,
                    all: function(types, MANAGER, "get_EnemyContextList", &[])?,
                    updater: function(types, "chainsaw.CharacterContext", "get_BodyUpdater", &[])?,
                    motion: function(types, "chainsaw.CharacterBodyUpdater", "get_Motion", &[])?,
                    state: function(types, "chainsaw.EnemyBaseContext", "get_ActionState", &[])?,
                    category: function(
                        types,
                        "chainsaw.EnemyActionStateInfo",
                        "get_Category",
                        &[],
                    )?,
                    layers: layers::Calls::find(types, &[])?,
                    object: function(
                        types,
                        "chainsaw.CharacterContext",
                        "get_BodyGameObject",
                        &[],
                    )?,
                    transform: function(types, "via.GameObject", "get_Transform", &[])?,
                    joints: Joints::find(types)?,
                })
            }
        }

        /// Onde ele está, no mundo.
        pub fn place(&self, c: Object, who: usize) -> Option<Vec3> {
            let all = list::objects(some((self.all)(c, some((self.manager)(c))?))?);
            let who = all.into_iter().find(|o| o.addr() == who)?;
            let body = some((self.object)(c, who))?;
            let [x, y, z] = self
                .joints
                .whole(c, some((self.transform)(c, body))?)
                .position;
            Some(Vec3::new(x, y, z))
        }

        /// Quem, o movimento da primeira camada, e em que quadro ele está.
        pub fn doing(&self, c: Object) -> Vec<(usize, String, f32)> {
            let all = some((self.manager)(c)).and_then(|m| some((self.all)(c, m)));
            let all = all.map_or_else(Vec::new, list::objects);
            let doing = |who: Object| {
                let body = some((self.updater)(c, who))?;
                let motion = some((self.motion)(c, body))?;
                let seen = self.layers.seen(c, motion, 1);
                let first = seen.first()?;
                let what = format!("{}.{} de {:.0}", first.now.bank, first.now.id, first.end);
                Some((who.addr(), what, first.frame))
            };
            let mut seen: Vec<_> = all.iter().copied().filter_map(doing).collect();
            // 1 = atacar, 2 = agarrar: o jogo diz isso de todo inimigo.
            seen.extend(all.into_iter().filter_map(|who| {
                let state = some((self.state)(c, who))?;
                let what = format!("ação {}", (self.category)(c, state));
                Some((who.addr(), what, 0.0))
            }));
            seen
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_who_is_near_and_faces_the_person_attacks_them() {
        let head = Vec3::new(0.0, 1.7, 0.0);
        let front = |z| Vec3::new(0.0, 0.0, z);
        assert!(targets(front(1.5), front(-1.0), head).is_some());
        assert_eq!(targets(front(1.5), front(1.0), head), None);
        assert_eq!(targets(front(5.0), front(-1.0), head), None);
        // Um andar abaixo.
        assert_eq!(targets(Vec3::new(0.0, -4.0, 1.0), front(-1.0), head), None);
    }

    #[test]
    fn each_blow_has_its_number() {
        let mut state = State::default();
        let seen = [Some(1), Some(1), None, Some(1), Some(2)].map(|o| state.blow(o));
        assert_eq!(seen, [1, 1, 1, 2, 3]);
    }
}

//! Os movimentos de um corpo deste jogo. Ler, contar e tocar é do Kit (`mb_re_types::layers`); aqui fica como achar a animação de
//! um personagem, e o que só este jogo tem.

use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use mb_re_types::blend::{Kind, Named, Numbers};
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
/// Quem leva este corpo agora. Quem já o largou continua a apontar para ele, e por isso não basta olhar o alvo.
fn taker(
    body: Object,
    mut all: impl Iterator<Item = Object>,
    takes: impl Fn(Object) -> Option<Object>,
) -> Option<Object> {
    all.find(|f| takes(*f) == Some(body))
}

#[cfg(test)]
pub use mb_re_types::layers::write;
pub use mb_re_types::layers::{
    Banks, Heard, Move, Playing, Seen, Teller, Tracker, from_number, number, read,
};
use mb_re_types::object::{Family, Slot, function, some};

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Do = extern "system-unwind" fn(Object, Object);
type Switch = extern "system-unwind" fn(Object, Object, bool);
type Ask = extern "system-unwind" fn(Object, Object) -> bool;
type Number = extern "system-unwind" fn(Object, Object) -> u32;

/// Parado de pé (`cha0_general`), o de quem ainda não disse nada.
pub const STANDING: &str = "0:1000.160.0.0.0";
/// Agachado, o de quem caiu.
pub const DOWN: &str = "0:1000.1160.0.0.0";

/// O que escolhe a mistura dos movimentos de quem joga: todas as variáveis de número de `Accessor_Ch0CommonMFsmUserVariables`. A ordem é a do
/// texto: só se acrescenta no fim.
const BLENDS: &[Named] = &[
    turn("MoveDir"),
    turn("DampingMoveDir"),
    turn("WatchDir"),
    real("MoveStickPower"),
    real("StickDampingPower"),
    real("WatchStickPower"),
    real("RunSpeed"),
    real("WheelSpeed"),
    real("WheelBlendRate"),
    whole("MotionVariationTreeIndex"),
    // Para onde ele quer ir: escolhe por que lado se começa a correr. Sem isto, o amigo saía correndo de costas.
    turn("TargetMoveDir"),
    turn("TargetWatchDir"),
    turn("InverseTargetWatchDir"),
    // Qual das versões do golpe. O nome é escrito assim no jogo. Sem isto, o amigo dava outra facada, de costas.
    whole("AttackVatiationId"),
    whole("MotionVariationId"),
    whole("LastDamageDirection"),
    real("DiffTargetWatchAndMove"),
    real("WalkSpeedMaxStickPower"),
];

const fn named(name: &'static str, kind: Kind) -> Named {
    Named { name, kind }
}

const fn turn(name: &'static str) -> Named {
    named(name, Kind::Turn)
}

const fn real(name: &'static str) -> Named {
    named(name, Kind::Real)
}

const fn whole(name: &'static str) -> Named {
    named(name, Kind::Whole)
}

pub struct Calls {
    layers: mb_re_types::layers::Calls,
    foes: Result<Numbers, String>,
    /// Quantas das que não vão já estão no registro: as das pessoas e as dos inimigos.
    told: [Mutex<usize>; 2],
    updater: Get,
    motion: Get,
    fsm: Get,
    enable: Switch,
    build: Do,
    #[cfg(debug_assertions)]
    map: Get,
    #[cfg(debug_assertions)]
    root: Number,
    lends: Get,
    file: Get,
    /// De quem é o corpo que esta máquina de movimentos leva, e se o leva agora.
    takes: Get,
    taking: Ask,
    object: Get,
    people: Family,
    lent: Slot,
}

/// Quem conta a outro jogo o que o corpo de quem joga aqui faz.
pub fn teller() -> Teller {
    Teller::of(BLENDS)
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        const BODY: &str = "chainsaw.CharacterBodyUpdater";
        const MOTION: &str = "via.motion.Motion";
        let layers = mb_re_types::layers::Calls::find(types, BLENDS)?;
        if let Some(why) = layers.no_values() {
            super::tell(&format!("o amigo anda sem a mistura dos passos: {why}"));
        }
        let foes = Numbers::find(types);
        if let Err(why) = &foes {
            super::tell(&format!(
                "os inimigos andam sem a mistura dos passos: {why}"
            ));
        }
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                layers,
                foes,
                told: Default::default(),
                updater: function(types, "chainsaw.CharacterContext", "get_BodyUpdater", &[])?,
                motion: function(types, BODY, "get_Motion", &[])?,
                fsm: function(types, BODY, "get_MotionFsm", &[])?,
                enable: function(types, "via.motion.MotionFsm2", "set_Enabled", &[])?,
                build: function(types, BODY, "setupMotionJackLayer", &[])?,
                #[cfg(debug_assertions)]
                map: function(types, MOTION, "get_JointMap", &[])?,
                #[cfg(debug_assertions)]
                root: function(types, MOTION, "get_RootMotion", &[])?,
                lends: function(types, BODY, "get_MotionJackFsm", &[])?,
                file: function(
                    types,
                    "via.motion.MotionJackFsm2",
                    "get_MotionBankAsset",
                    &[],
                )?,
                takes: function(
                    types,
                    "via.motion.MotionJackFsm2",
                    "get_TargetGameObject",
                    &[],
                )?,
                taking: function(
                    types,
                    "via.motion.MotionJackFsm2",
                    "get_AnyLayerJacked",
                    &[],
                )?,
                object: function(
                    types,
                    "chainsaw.CharacterContext",
                    "get_BodyGameObject",
                    &[],
                )?,
                people: Family::of(types, "chainsaw.PlayerBodyUpdater")?,
                lent: Slot::of(
                    types,
                    "chainsaw.PlayerBodyUpdater",
                    "_DynamicMotionJackBank",
                )?,
            })
        }
    }

    pub fn motion_of(&self, c: Object, who: Object) -> Option<Object> {
        some((self.motion)(c, some((self.updater)(c, who))?))
    }

    /// De que arquivo são os movimentos que outra coisa empresta agora a quem joga aqui: o inimigo que ele chuta, derruba, esfaqueia no chão ou
    /// que o agarra, ou a peça do cenário que ele usa. O jogo os põe todos sob o mesmo número de banco.
    ///
    /// O banco só fica no corpo dele com as peças. No golpe com um inimigo quem guarda o arquivo é o inimigo, e ele diz que corpo leva.
    pub fn lent(&self, c: Object, me: Object, others: impl Iterator<Item = Object>) -> Option<u32> {
        let own = self
            .lent_bank(c, me)
            .and_then(|b| self.layers.file_of(c, b));
        own.or_else(|| {
            let body = some((self.object)(c, me))?;
            let all = others.filter_map(|o| some((self.lends)(c, some((self.updater)(c, o))?)));
            let takes = |f| some((self.takes)(c, f)).filter(|_| (self.taking)(c, f));
            let fsm = taker(body, all, takes)?;
            let file = self.file(c, some((self.file)(c, fsm))?)?;
            static TOLD: std::sync::Once = std::sync::Once::new();
            TOLD.call_once(|| super::tell("golpe com um inimigo: o movimento vem do arquivo dele"));
            Some(file)
        })
    }

    pub fn lent_bank(&self, c: Object, me: Object) -> Option<Object> {
        let updater = some((self.updater)(c, me)).filter(|u| self.people.has(*u))?;
        self.lent.get(updater)
    }

    /// O que um personagem empresta a quem luta com ele. Todo corpo do jogo o tem, e por isso vale para qualquer inimigo.
    pub fn lends(&self, c: Object, who: Object) -> Option<Object> {
        let fsm = some((self.lends)(c, some((self.updater)(c, who))?))?;
        some((self.file)(c, fsm))
    }

    pub fn file(&self, c: Object, holder: Object) -> Option<u32> {
        self.layers.file(c, holder)
    }

    /// O que as `most` primeiras camadas de alguém tocam.
    pub fn seen(&self, c: Object, who: Object, most: u32) -> Vec<Seen> {
        let motion = self.motion_of(c, who);
        motion.map_or_else(Vec::new, |m| self.layers.seen(c, m, most))
    }

    /// Os valores que escolhem a mistura dos movimentos de alguém: a direção do passo, a pressa.
    pub fn values(&self, c: Object, who: Object) -> Vec<f32> {
        let motion = self.motion_of(c, who);
        let all = motion.map_or_else(Vec::new, |m| self.layers.values(c, m));
        self.wonder(0, "do corpo", self.layers.values_left_out());
        all
    }

    /// O mesmo, de um inimigo.
    pub fn foe_values(&self, c: Object, who: Object) -> Vec<f32> {
        let motion = self.motion_of(c, who).zip(self.foes.as_ref().ok());
        motion.map_or_else(Vec::new, |(m, foes)| {
            let all = foes.seen(c, m);
            self.wonder(1, "de inimigo", foes.left_out());
            all
        })
    }

    /// Põe na cópia de um inimigo os valores do jogo que o move.
    pub fn blend_foe(&self, c: Object, who: Object, wanted: &[f32]) {
        if let Some((motion, foes)) = self.motion_of(c, who).zip(self.foes.as_ref().ok()) {
            foes.put(c, motion, wanted);
        }
    }

    /// As variáveis que não vão, cada uma uma vez.
    fn wonder(&self, whose: usize, name: &str, all: Vec<String>) {
        let mut told = (self.told[whose].lock()).unwrap_or_else(PoisonError::into_inner);
        for what in &all[(*told).min(all.len())..] {
            super::tell(&format!("variável {name} que não vai: {what}"));
        }
        *told = all.len();
    }

    /// Que variação dos bancos alguém usa agora.
    pub fn kind(&self, c: Object, who: Object) -> Option<u32> {
        self.motion_of(c, who).map(|m| self.layers.kind(c, m))
    }

    /// Um policial nasce com uma camada só; o jogo sabe criar mais cinco, e nelas tocam os braços: mira, faca, recarga.
    pub fn complete(&self, c: Object, who: Object) {
        let count = (self.motion_of(c, who)).map_or(0, |m| self.layers.layers(c, m));
        if count == 1
            && let Some(updater) = some((self.updater)(c, who))
        {
            (self.build)(c, updater);
        }
    }

    /// Prova: quantas camadas, de que arquivo são as máscaras, e o que faz com a raiz.
    #[cfg(debug_assertions)]
    pub fn build_of(&self, c: Object, who: Object) -> String {
        let one = |m| {
            let map = some((self.map)(c, m)).and_then(|m| self.layers.file(c, m));
            let (count, root) = (self.layers.layers(c, m), (self.root)(c, m));
            let kept = self.layers.kept(c, m);
            format!("camadas {count} máscaras {map:?} raiz {root} misturas {kept:?}")
        };
        self.motion_of(c, who).map_or_else(String::new, one)
    }

    /// A inteligência do jogo volta a escolher os movimentos dele, ou deixa de escolher.
    pub fn think(&self, c: Object, who: Object, on: bool) {
        let fsm = some((self.updater)(c, who)).and_then(|u| some((self.fsm)(c, u)));
        if let Some(fsm) = fsm {
            (self.enable)(c, fsm, on);
        }
    }

    /// `who` tem todos os movimentos que se pedem?
    pub fn knows(&self, c: Object, who: Object, wanted: &Heard) -> bool {
        (self.motion_of(c, who)).is_none_or(|m| self.layers.knows(c, m, wanted))
    }

    /// Toca em `who` o que falta de `wanted`, com os bancos que ele já tem.
    pub fn play(&self, c: Object, who: Object, playing: &mut Playing, wanted: &[Move]) {
        if let Some(motion) = self.motion_of(c, who) {
            (self.layers).play(c, motion, playing, wanted);
        }
    }

    /// `who`, o corpo de um amigo, faz o que ele faz no jogo dele. `me` é quem joga aqui, que empresta os bancos do Leon e não muda em nada.
    /// Devolve os movimentos que não existem aqui, uma vez cada.
    pub fn mirror(
        &self,
        c: Object,
        [who, me]: [Object; 2],
        playing: &mut Playing,
        heard: &Heard,
        banks: impl FnOnce() -> Banks,
        crouched: bool,
    ) -> Vec<Move> {
        let Some((motion, lender)) = self.motion_of(c, who).zip(self.motion_of(c, me)) else {
            return Vec::new();
        };
        let instead = read(if crouched { DOWN } else { STANDING });
        let now = Instant::now();
        (self.layers).mirror(c, motion, playing, heard, lender, banks, &instead, now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standing_and_down_can_be_read() {
        assert!(!read(STANDING).is_empty() && !read(DOWN).is_empty());
    }

    /// A espingarda do amigo ficava com o cano para cima e a mão esquerda no ar: o banco comum do Leon tomava o lugar do dela.
    #[test]
    fn the_moves_of_the_friends_weapon_win_over_the_common_ones() {
        let mut at = [0u8; 3];
        let [common, pistol, shotgun] = std::array::from_fn(|i| (&raw mut at[i]).cast());
        // Como o Leon os tem com a pistola na mão: o comum, e depois o da arma dele.
        let leon = [common, pistol];
        for (weapon, not) in [(shotgun, pistol), (pistol, pistol)] {
            let banks = Banks {
                weapon: vec![weapon],
                not: vec![not],
                ..Banks::default()
            };
            let all = mb_re_types::layers::together(leon.into_iter(), &banks);
            // Com o mesmo número nos dois, o jogo toca o do último.
            assert_eq!(all, [common, weapon]);
        }
    }

    /// No chute e no golpe final o movimento é do inimigo, e o corpo do amigo ficava parado: ninguém dizia de que arquivo ele era.
    #[test]
    fn the_foe_that_takes_the_body_now_is_the_one_that_lends() {
        let mut at = [0u8; 5];
        let [leon, other, past, elsewhere, now] =
            std::array::from_fn(|i| (&raw mut at[i]).cast::<std::ffi::c_void>());
        let takes = |f: Object| match f {
            f if f == now => Some(leon),
            f if f == elsewhere => Some(other),
            _ => None,
        };
        let all = [past, elsewhere, now];
        assert_eq!(taker(leon, all.into_iter(), takes), Some(now));
        assert_eq!(taker(leon, [past, elsewhere].into_iter(), takes), None);
    }

    /// As de número de `Accessor_Ch0CommonMFsmUserVariables`, lidas do jogo. Faltava a do golpe, e a facada do amigo era outra.
    #[test]
    fn every_number_that_picks_a_blend_goes() {
        let all = "MoveDir TargetMoveDir StickDampingPower MoveStickPower WatchDir TargetWatchDir InverseTargetWatchDir WatchStickPower \
                   MotionVariationTreeIndex AttackVatiationId MotionVariationId LastDamageDirection WheelSpeed WheelBlendRate RunSpeed \
                   DiffTargetWatchAndMove WalkSpeedMaxStickPower DampingMoveDir";
        for name in all.split_whitespace() {
            assert!(super::BLENDS.iter().any(|b| b.name == name), "{name}");
        }
        assert_eq!(super::BLENDS.len(), all.split_whitespace().count());
    }
}

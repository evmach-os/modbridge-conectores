//! A roupa de um personagem no corpo de outro: o Leon no corpo do amigo, e o policial em quem joga. Quem veste é o próprio jogo, com a
//! função que ele usa para trocar de roupa.

use std::time::{Duration, Instant};

use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{function, some};

type GetStatic = extern "system-unwind" fn(Object) -> Object;
type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Is = extern "system-unwind" fn(Object, Object) -> bool;
type Number = extern "system-unwind" fn(Object, Object) -> i32;
type Set = extern "system-unwind" fn(Object, Object, i32);
type Has = extern "system-unwind" fn(Object, Object, i32, u32) -> bool;
type Change = extern "system-unwind" fn(Object, Object, Object, u32, Object);

/// De quem é a roupa (`chainsaw.CharacterKindID`), e qual delas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Costume {
    kind: i32,
    number: u32,
}

pub struct Calls {
    people: GetStatic,
    clothes: Get,
    has: Has,
    change: Change,
    body: Get,
    changing: Is,
    kind: Number,
    set_kind: Set,
    number: Number,
    set_number: Set,
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        const PEOPLE: &str = "chainsaw.CharacterManager";
        const WHO: &str = "chainsaw.CharacterContext";
        const CHANGE: &[&str] = &[WHO, "System.UInt32", "System.Action`1"];
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                people: function(types, PEOPLE, "get_Instance", &[])?,
                clothes: function(types, PEOPLE, "get_CostumeManager", &[])?,
                has: function(types, "chainsaw.CostumeManager", "isExistAsset", &[])?,
                change: function(types, PEOPLE, "requestCostumeChange", CHANGE)?,
                body: function(types, WHO, "get_BodyGameObject", &[])?,
                changing: function(types, WHO, "get_IsCostumeChanging", &[])?,
                kind: function(types, WHO, "get_KindID", &[])?,
                set_kind: function(types, WHO, "set_KindID", &[])?,
                number: function(types, WHO, "get_CostumePresetID", &[])?,
                set_number: function(types, WHO, "set_CostumePresetID", &[])?,
            })
        }
    }

    /// A roupa que é dele mesmo.
    fn own(&self, c: Object, who: Object) -> Costume {
        Costume {
            kind: (self.kind)(c, who),
            number: (self.number)(c, who).cast_unsigned(),
        }
    }

    fn has(&self, c: Object, what: Costume) -> bool {
        let people = some((self.people)(c));
        let clothes = people.and_then(|p| some((self.clothes)(c, p)));
        clothes.is_some_and(|all| (self.has)(c, all, what.kind, what.number))
    }

    fn changing(&self, c: Object, who: Object) -> bool {
        (self.changing)(c, who)
    }

    /// Pede a troca. Falso = o jogo não tem essa roupa agora.
    fn wear(&self, c: Object, who: Object, what: Costume) -> bool {
        let Some(people) = some((self.people)(c)) else {
            return false;
        };
        if !self.has(c, what) {
            return false;
        }
        // O pedido lê de quem é a roupa no próprio personagem, e não faz nada se o número for o que ele já tem. Só durante a chamada ele
        // diz ser o outro e não ter roupa: ninguém mais lê isso neste meio, e o número é o que o jogo guarda no save.
        let own = self.own(c, who);
        (self.set_number)(c, who, 0);
        (self.set_kind)(c, who, what.kind);
        (self.change)(c, people, who, what.number, std::ptr::null_mut());
        (self.set_kind)(c, who, own.kind);
        (self.set_number)(c, who, own.number.cast_signed());
        true
    }
}

/// Entre um pedido e o próximo, quando o jogo ainda não tem a roupa.
const AGAIN: Duration = Duration::from_secs(1);
/// A roupa com que a história começa. O Leon e os policiais têm uma com este número.
const FIRST: u32 = 160_198_385;

/// Os números a pedir, do melhor para o pior. O dele mesmo anda com a história, e nos policiais esse número é o queimado ou o infectado:
/// vestido de outro, vale sempre a roupa do começo (relato de 02/01/2027).
fn numbers(own: Costume, kind: i32) -> [u32; 2] {
    match kind == own.kind {
        true => [own.number, FIRST],
        false => [FIRST, own.number],
    }
}

/// Em que corpo a roupa foi posta: noutro corpo, ou com outro número, o jogo já o vestiu de novo.
type On = (usize, usize, u32);

/// De quem é a roupa que um personagem deve vestir.
#[derive(Default)]
pub struct Wardrobe {
    /// O tipo do dono da roupa; `None` = a dele mesmo.
    pub wants: Option<i32>,
    /// Uma cena da história vai começar: nela aparece ele mesmo.
    pub in_story: bool,
    /// Quem a veste a vê de dentro.
    pub in_headset: bool,
    worn: Option<(On, i32)>,
    tried: Option<Instant>,
    refused: bool,
}

impl Wardrobe {
    /// Nada a trocar, nem a devolver.
    pub fn is_idle(&self) -> bool {
        self.wants.is_none() && self.worn.is_none()
    }

    /// De quem é a roupa vestida agora, se não é a dele mesmo.
    pub fn worn(&self) -> Option<i32> {
        self.worn.map(|(_, kind)| kind)
    }

    /// Precisa pedir? `kind` = de quem é a roupa que ele tem de vestir.
    fn lacks(&mut self, on: On, own: i32, kind: i32, now: Instant) -> bool {
        // Num corpo novo, o jogo já pôs a dele mesmo.
        let wears = self.worn.filter(|w| w.0 == on).map_or(own, |w| w.1);
        if wears == kind {
            self.worn = (kind != own).then_some((on, kind));
            return false;
        }
        let soon = (self.tried).is_some_and(|t| now.duration_since(t) < AGAIN);
        if !soon {
            self.tried = Some(now);
        }
        !soon
    }

    /// A cada passo do jogo, fora das cenas.
    pub fn follow(&mut self, c: Object, calls: &Calls, who: Object) {
        if self.is_idle() || calls.changing(c, who) {
            return;
        }
        let Some(body) = some((calls.body)(c, who)) else {
            return;
        };
        let own = calls.own(c, who);
        let kind = (self.wants.filter(|_| !self.in_story)).unwrap_or(own.kind);
        let kind = match self.in_headset {
            true => super::body::from_inside(kind),
            false => kind,
        };
        let on = (who.addr(), body.addr(), own.number);
        if !self.lacks(on, own.kind, kind, Instant::now()) {
            return;
        }
        let worn = numbers(own, kind).into_iter().find(|number| {
            calls.wear(
                c,
                who,
                Costume {
                    kind,
                    number: *number,
                },
            )
        });
        if worn.is_some() {
            self.worn = Some((on, kind));
        }
        if worn.is_some() || !std::mem::replace(&mut self.refused, true) {
            super::tell(&format!("roupa {kind} em {}: {worn:?}", own.kind));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_wears_another_never_follows_the_story() {
        let own = Costume {
            kind: 100_000,
            number: 7,
        };
        assert_eq!(numbers(own, 200_036)[0], FIRST);
        assert_eq!(numbers(own, 100_000)[0], 7, "a dele mesmo volta como está");
    }

    #[test]
    fn a_new_body_is_dressed_again_and_the_old_clothes_come_back() {
        let (now, later) = (Instant::now(), Instant::now() + AGAIN);
        let mut w = Wardrobe::default();
        assert!(w.is_idle());
        w.wants = Some(2);
        assert!(w.lacks((1, 1, 7), 1, 2, now));
        assert!(!w.lacks((1, 1, 7), 1, 2, now), "espera antes de repetir");
        assert!(w.lacks((1, 1, 7), 1, 2, later), "não deu: pede de novo");
        w.worn = Some(((1, 1, 7), 2));
        assert!(!w.lacks((1, 1, 7), 1, 2, later + AGAIN));
        // O jogo criou outro corpo, ou trocou a roupa pela história.
        assert!(w.lacks((1, 2, 7), 1, 2, later + AGAIN));
        assert!(w.lacks((1, 1, 8), 1, 2, later + AGAIN * 2));
        // Fim da sala: a dele volta, e não há mais nada a fazer.
        w.wants = None;
        assert!(!w.is_idle());
        assert!(w.lacks((1, 1, 7), 1, 1, later + AGAIN * 3));
        w.worn = Some(((1, 1, 7), 1));
        assert!(!w.lacks((1, 1, 7), 1, 1, later + AGAIN * 4));
        assert!(w.is_idle());
    }
}

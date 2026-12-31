//! O mecanismo de cada arma de fogo do jogo, pelo modelo dela e não pela munição: as tecnológicas e as inteligentes também.
//!
//! O jogo diz o modelo no `friendlyName` do registro, que todas as variantes herdam, também as icônicas. O mecanismo vem dos sons e das
//! juntas das animações de recarga dele, e da capacidade. Quem faz as contas da recarga é o [`mb_vr_hands::reload`].

use mb_vr::math::Vec3;
use mb_vr_hands::holster::Piece;
use mb_vr_hands::reload::{Action, Feed, Kind, Mechanism, Points, When};

/// `gamedataItemType`.
const ASSAULT: i64 = 76;
const AXE: i64 = 77;
const CHAINSWORD: i64 = 78;
pub const FISTS: i64 = 79;
const HAMMER: i64 = 81;
const HANDGUN: i64 = 82;
/// Arrancada do suporte, não tem recarga.
const HEAVY: i64 = 83;
const KATANA: i64 = 84;
const KNIFE: i64 = 85;
const LONG_BLADE: i64 = 87;
const MACHETE: i64 = 88;
const OTHER_MELEE: i64 = 89;
const ONE_HANDED_CLUB: i64 = 90;
const REVOLVER: i64 = 92;
const SHORT_BLADE: i64 = 94;
const SHOTGUN: i64 = 95;
const DOUBLE_SHOTGUN: i64 = 96;
const SWORD: i64 = 99;
const TWO_HANDED_CLUB: i64 = 100;

/// Como uma arma se recarrega.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Way {
    pub kind: Kind,
    /// `None` = o do tipo.
    pub how: Option<Mechanism>,
    pub points: Option<Points>,
    /// Todas de uma vez, como num carregador rápido; senão, uma a uma.
    pub whole: bool,
}

const fn way(kind: Kind) -> Way {
    Way {
        kind,
        how: None,
        points: None,
        whole: false,
    }
}

const fn magazine(kind: Kind, action: Action, when: When) -> Way {
    Way {
        how: Some(Mechanism {
            feed: Feed::Magazine,
            action,
            when,
        }),
        ..way(kind)
    }
}

/// O carregador entra e a arma está pronta: não há peça para armar.
const fn ready(kind: Kind) -> Way {
    magazine(kind, Action::None, When::Never)
}

/// O tambor sai inteiro, com as balas, pelo lado esquerdo.
const DRUM: Points = Points {
    load: Vec3::new(-0.02, 0.03, -0.07),
    eject: Vec3::new(-0.06, 0.0, 0.0),
    ..Points::of(Kind::Pistol)
};

/// Pelo nome do modelo no registro. Quem não está aqui é uma arma de carregador comum: [`usual`].
fn known(model: &str) -> Option<Way> {
    Some(match model {
        // Telha a cada disparo, cartucho a cartucho.
        "carnage" | "tactician" => way(Kind::Pump),
        // Quebram o cano, dois cartuchos.
        "igla" | "palica" | "testera" | "blunderbuss" => way(Kind::Break),
        // Espingardas de carregador.
        "crusher" | "pozhar" => way(Kind::LongGun),
        "zhuo" => ready(Kind::LongGun),
        // Tambor que abre, e as balas de uma vez.
        "overture" | "burya" => Way {
            whole: true,
            ..way(Kind::Revolver)
        },
        // O tambor é o próprio carregador.
        "nova" | "quasar" => Way {
            points: Some(DRUM),
            ..ready(Kind::Pistol)
        },
        // Troca o bloco inteiro.
        "metel" => way(Kind::Pistol),
        "chao" => ready(Kind::Pistol),
        "senkoh" | "achilles" | "rasetsu" | "hercules" => ready(Kind::LongGun),
        // Ferrolho a cada tiro: um com carregador, o outro de um tiro só.
        "grad" => magazine(Kind::Bolt, Action::Bolt, When::Shot),
        "ashura" => way(Kind::Bolt),
        // Descartável, e a que não tem animação de recarga de V: nada a imitar.
        "slaughtomatic" | "authority" | "hmg" => way(Kind::Simple),
        _ => return None,
    })
}

/// O padrão da classe, para as de carregador com ferrolho ou alavanca só quando vazias, e para as armas de outros mods.
fn usual(item_type: i64) -> Way {
    way(match item_type {
        HANDGUN => Kind::Pistol,
        // Sem saber o modelo, o mecanismo destas muda demais de uma para outra.
        REVOLVER | HEAVY | SHOTGUN | DOUBLE_SHOTGUN => Kind::Simple,
        _ => Kind::LongGun,
    })
}

/// `name` é o `friendlyName` do registro: `w_shotgun_budget_carnage`.
pub fn of(name: &str, item_type: i64) -> Way {
    let model = name.rsplit('_').next().unwrap_or_default();
    known(&model.to_ascii_lowercase()).unwrap_or_else(|| usual(item_type))
}

/// O que ela é para os lugares do corpo. `one_handed` = a marca do jogo nas de fogo de uma mão. `None` = não se guarda no corpo.
pub fn piece(item_type: i64, one_handed: bool) -> Option<Piece> {
    Some(match item_type {
        KNIFE | SHORT_BLADE => Piece::Knife,
        CHAINSWORD | HAMMER | LONG_BLADE | TWO_HANDED_CLUB => Piece::Great,
        AXE | KATANA | MACHETE | OTHER_MELEE | ONE_HANDED_CLUB | SWORD => Piece::Club,
        FISTS => return None,
        ASSAULT..=SWORD if one_handed => Piece::Pistol,
        ASSAULT..=SWORD => Piece::Long,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// O mecanismo de cada modelo, pelo nome que o jogo dá ao registro.
    #[test]
    fn each_model_reloads_by_its_own_mechanism() {
        let how = |name: &str, item_type| {
            let way = of(name, item_type);
            let how = way.how.unwrap_or(way.kind.mechanism());
            (way.kind != Kind::Simple).then_some((how.feed, how.action, how.when))
        };
        use {Action as A, Feed as F, When as W};
        for (name, item_type, wanted) in [
            (
                "w_shotgun_budget_carnage",
                95,
                Some((F::Loose, A::Pump, W::Shot)),
            ),
            (
                "w_shotgun_constitutional_tactician",
                95,
                Some((F::Loose, A::Pump, W::Shot)),
            ),
            (
                "w_shotgun_dual_rostovic_igla",
                96,
                Some((F::Barrel, A::None, W::Never)),
            ),
            // A Satara.
            (
                "w_2020_shotgun_blunderbuss",
                96,
                Some((F::Barrel, A::None, W::Never)),
            ),
            (
                "w_revolver_militech_crusher",
                95,
                Some((F::Magazine, A::Slide, W::Empty)),
            ),
            ("w_shotgun_zhuo", 95, Some((F::Magazine, A::None, W::Never))),
            (
                "w_revolver_malorian_overture",
                92,
                Some((F::Cylinder, A::None, W::Never)),
            ),
            (
                "w_revolver_darra_nova",
                92,
                Some((F::Magazine, A::None, W::Never)),
            ),
            (
                "w_revolver_techtronika_metel",
                92,
                Some((F::Magazine, A::Slide, W::Empty)),
            ),
            (
                "w_rifle_sniper_techtronika_grad",
                97,
                Some((F::Magazine, A::Bolt, W::Shot)),
            ),
            (
                "w_rifle_sniper_tsunami_ashura",
                97,
                Some((F::Top, A::Bolt, W::Shot)),
            ),
            (
                "w_rifle_sniper_tsunami_nekomata",
                97,
                Some((F::Magazine, A::Slide, W::Empty)),
            ),
            (
                "w_special__militech_hercules",
                93,
                Some((F::Magazine, A::None, W::Never)),
            ),
            (
                "w_handgun_militech_lexington",
                82,
                Some((F::Magazine, A::Slide, W::Empty)),
            ),
            (
                "w_submachinegun_darra_pulsar",
                98,
                Some((F::Magazine, A::Slide, W::Empty)),
            ),
            ("w_handgun_budget_slaughtomatic", 82, None),
            ("w_militech_hmg", 83, None),
            // De outro mod: a classe decide; onde ela não basta, o gesto simples.
            ("minha_arma", 82, Some((F::Magazine, A::Slide, W::Empty))),
            ("", 95, None),
            ("", 92, None),
        ] {
            assert_eq!(how(name, item_type), wanted, "{name}");
        }
        assert!(of("w_revolver_techtronika_burya", 92).whole);
    }

    #[test]
    fn each_weapon_has_its_size() {
        for (item_type, one_handed, wanted) in [
            (85, false, Some(Piece::Knife)),
            (84, false, Some(Piece::Club)),
            (81, false, Some(Piece::Great)),
            (82, true, Some(Piece::Pistol)),
            (95, true, Some(Piece::Pistol)),
            (95, false, Some(Piece::Long)),
            (97, false, Some(Piece::Long)),
            (79, false, None),
            (16, false, None),
        ] {
            assert_eq!(piece(item_type, one_handed), wanted, "{item_type}");
        }
    }
}

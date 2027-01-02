//! Os personagens que só vêm para um: os invasores que o jogo manda sozinho e os ajudantes de um sinal branco. Cada um já está no mapa dos dois
//! jogos, desligado, e um roteiro só o liga no de quem está em brasa e entra na área dele, ou toca no sinal: o outro jogo ficava com ele
//! invisível. Aqui a marca que o chama passa de um jogo para o outro, e é o roteiro de cada um que o liga (`conectores/darksouls3/docs/MARCAS.md`).

use mb_loader::memory::{Memory, ProcessMemory};

use crate::flags::{self, Flags};
use crate::{objects, world};

struct Invader {
    /// O número dele nos roteiros.
    entity: u32,
    /// Chama; ele está aqui; já foi derrotado (num ajudante, o chefe dele já foi); já foi embora.
    calls: u32,
    here: u32,
    beaten: u32,
    gone: u32,
    /// Veio por um sinal branco, para lutar do nosso lado.
    helps: bool,
}

/// Os do roteiro comum `20005750`: a marca que o chama é a mesma que diz que ele está aqui.
const fn common(entity: u32, beaten: u32) -> Invader {
    Invader {
        entity,
        calls: beaten + 4_000,
        here: beaten + 4_000,
        beaten,
        gone: beaten + 5_000,
        helps: false,
    }
}

/// Os do roteiro comum `20005720`, que espera a mesma marca do sinal (`20005701`).
const fn helper(entity: u32, beaten: u32, calls: u32, gone: u32) -> Invader {
    Invader {
        entity,
        calls,
        here: calls,
        beaten,
        gone,
        helps: true,
    }
}

const ALL: [Invader; 45] = [
    common(3_300_180, 13_300_180), // Heysel
    common(3_300_182, 13_300_182), // Heysel
    common(3_300_184, 13_300_184), // Sombra Pálida
    common(3_500_194, 13_500_194), // Kirk
    common(3_700_193, 13_700_193), // Creighton
    common(3_700_194, 13_700_194), // Sombra Pálida
    common(3_800_196, 13_800_196), // Tsorig
    common(3_900_192, 13_900_192), // Alva
    common(4_000_197, 14_000_197), // Kriemhild
    // Da segunda expansão, no roteiro `20005752`, que usa as marcas do mesmo jeito.
    common(5_100_170, 15_100_170),
    common(5_100_172, 15_100_172),
    common(5_100_174, 15_100_174),
    helper(3_000_190, 13_000_800, 13_005_700, 13_005_701), // Albert
    helper(3_000_191, 13_000_800, 13_005_705, 13_005_706), // Mestre da Espada
    helper(3_000_192, 13_000_830, 13_005_710, 13_005_711), // Hawkwood
    helper(3_010_191, 13_010_800, 13_014_191, 13_015_191), // Sirris
    helper(3_010_192, 13_010_800, 13_014_192, 13_015_192), // Eygon
    helper(3_200_190, 13_200_931, 13_204_190, 13_205_190), // Hawkwood
    helper(3_300_192, 13_300_850, 13_304_192, 13_305_192), // Eygon
    helper(3_300_193, 13_300_800, 13_304_913, 13_305_193), // Gotthard
    helper(3_300_194, 13_300_800, 13_304_194, 13_305_194), // Heysel
    helper(3_300_195, 13_300_800, 13_304_195, 13_305_195), // Sombra Pálida
    helper(3_300_196, 13_300_800, 13_304_196, 13_305_196), // Sirris
    helper(3_410_190, 13_410_830, 13_414_190, 13_415_190), // Sirris
    helper(3_410_191, 13_410_830, 13_414_191, 13_415_191), // Orbeck
    helper(3_500_190, 13_500_800, 13_504_190, 13_505_190), // Anri
    helper(3_500_191, 13_500_800, 13_504_191, 13_505_191), // Anri
    helper(3_500_192, 13_500_800, 13_504_192, 13_505_192), // Horace
    helper(3_500_193, 13_500_800, 13_504_193, 13_505_193), // Sirris
    helper(3_700_190, 13_700_850, 13_704_190, 13_705_190), // Anri
    helper(3_700_195, 13_700_850, 13_704_195, 13_705_195), // Anri
    helper(3_700_191, 13_700_850, 13_704_191, 13_705_191), // Gotthard
    helper(3_700_192, 13_700_850, 13_704_192, 13_705_192), // Sombra Pálida
    helper(3_800_193, 13_800_830, 13_804_193, 13_805_193), // Cuculus
    helper(3_800_195, 13_800_830, 13_804_195, 13_805_195), // Tsorig
    helper(4_000_190, 14_000_830, 14_004_190, 14_005_190), // Mestre da Espada
    helper(4_100_190, 14_100_800, 14_104_190, 14_105_190), // Yuria
    helper(4_100_191, 14_100_800, 14_104_191, 14_105_191), // Sombra Pálida
    helper(5_000_170, 15_000_800, 15_004_170, 15_005_170),
    helper(5_000_174, 15_000_800, 15_004_174, 15_005_174),
    helper(5_100_190, 15_100_850, 15_104_190, 15_105_190),
    helper(5_100_192, 15_100_800, 15_104_192, 15_105_192),
    // Hodrick, que tem roteiros próprios nos dois mapas, e o invasor do mundo pintado de Ariandel.
    Invader {
        entity: 3_100_190,
        calls: 13_105_160,
        here: 13_105_161,
        beaten: 13_100_720,
        gone: 13_105_162,
        helps: false,
    },
    Invader {
        entity: 3_300_170,
        calls: 13_305_160,
        here: 13_305_161,
        beaten: 13_300_160,
        gone: 13_305_162,
        helps: false,
    },
    Invader {
        entity: 4_500_176,
        calls: 14_505_185,
        here: 14_505_186,
        beaten: 14_500_176,
        gone: 0,
        helps: false,
    },
];

pub fn is_one(entity: u32) -> bool {
    ALL.iter().any(|i| i.entity == entity)
}

/// Os que estão aqui agora (verdadeiro) e os que foram embora vivos.
pub fn now(is_on: impl Fn(u32) -> Option<bool>) -> Vec<(u32, bool)> {
    let on = |id| is_on(id) == Some(true);
    let one = |i: &Invader| {
        // Quem ajuda ainda está aqui por um instante depois de o chefe cair, e é o jogo que o chamou que o manda embora.
        if on(i.beaten) && !i.helps {
            return None;
        }
        let gone = on(i.gone);
        (gone || on(i.here)).then_some((i.entity, !gone))
    };
    ALL.iter().filter_map(one).collect()
}

/// As marcas a ligar para que ele venha, ou vá embora, como no jogo do amigo. Nada a fazer: vazio.
fn turns(entity: u32, comes: bool, is_on: impl Fn(u32) -> Option<bool>) -> Option<u32> {
    let i = ALL.iter().find(|i| i.entity == entity)?;
    let [beaten, gone, here] = [i.beaten, i.gone, i.here].map(|id| is_on(id) == Some(true));
    if gone || beaten && (comes || !i.helps) {
        return None;
    }
    match comes {
        true => (!here).then_some(i.calls),
        false => here.then_some(i.gone).filter(|id| *id != 0),
    }
}

/// Os ajudantes caídos que ainda contam como presentes: o jogo só liga a marca de sair de quem ele mesmo chamou. Devolve essas marcas.
pub fn fallen(dead: &[u32], is_on: impl Fn(u32) -> Option<bool>) -> Vec<u32> {
    let lies = |i: &&Invader| i.helps && dead.contains(&i.entity);
    let here = |i: &&Invader| is_on(i.here) == Some(true) && is_on(i.gone) == Some(false);
    let all = ALL.iter().filter(lies).filter(here);
    all.map(|i| i.gone).collect()
}

/// Um amigo diz que ele veio, ou que foi embora.
///
/// # Safety
/// Num quadro do jogo, com a partida aberta.
pub unsafe fn told(flags: &Flags<ProcessMemory>, entity: u32, comes: bool) {
    let Some(id) = turns(entity, comes, |id| flags.get(id)) else {
        return;
    };
    let Some(spot) = flags.find(id).filter(|_| flags.get(id) == Some(false)) else {
        return;
    };
    // SAFETY: achado agora, por contrato de quem chama.
    unsafe { flags::set(spot, true) };
    // Quem o tira do mundo numa invasão comum é o jogo que o chamou: aqui ele foi ligado pela marca, e sai do mesmo jeito que um roteiro o tira.
    if !comes {
        let m = &ProcessMemory;
        let all = objects::get(objects::WORLD).map(|w| world::read(m, w));
        let him = all
            .iter()
            .flatten()
            .find(|b| entity_of(m, b.chr) == Some(entity));
        if let Some(b) = him {
            world::switch_off(m, b.chr);
        }
    }
    let what = if comes { "veio" } else { "foi embora" };
    let who = (ALL.iter().any(|i| i.entity == entity && i.helps)).then_some("ajudante");
    let who = who.unwrap_or("invasor");
    tracing::info!("{who} {entity}: {what} no jogo de um amigo, e aqui também");
}

/// A ficha de um personagem do mapa para os roteiros: a tabela, o número e de quem é.
const CARD: u64 = 0x2090;
const CARD_NUMBER: u64 = 0x08;

pub fn entity_of<M: Memory>(m: &M, chr: u64) -> Option<u32> {
    m.u32(m.ptr(chr + CARD)? + CARD_NUMBER)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HODRICK: u32 = 3_100_190;
    const HEYSEL: u32 = 3_300_180;

    fn with(on: &[u32]) -> impl Fn(u32) -> Option<bool> {
        |id| Some(on.contains(&id))
    }

    #[test]
    fn the_marks_of_a_common_one_follow_the_map() {
        let h = ALL.iter().find(|i| i.entity == HEYSEL).unwrap();
        assert_eq!(
            [h.calls, h.here, h.gone],
            [13_304_180, 13_304_180, 13_305_180]
        );
    }

    #[test]
    fn he_is_told_while_he_is_here_and_when_he_leaves() {
        assert!(now(with(&[])).is_empty());
        assert!(now(|_| None).is_empty(), "o mapa não está aberto");
        assert_eq!(now(with(&[13_304_180])), [(HEYSEL, true)]);
        assert_eq!(now(with(&[13_304_180, 13_305_180])), [(HEYSEL, false)]);
        assert!(now(with(&[13_304_180, 13_300_180])).is_empty(), "derrotado");
    }

    #[test]
    fn a_friend_brings_him_once_and_never_back_from_defeat() {
        assert_eq!(turns(HODRICK, true, with(&[])), Some(13_105_160));
        assert_eq!(turns(HODRICK, true, with(&[13_105_161])), None, "já veio");
        assert_eq!(turns(HODRICK, true, with(&[13_100_720])), None, "derrotado");
        assert_eq!(turns(HODRICK, false, with(&[13_105_161])), Some(13_105_162));
        assert_eq!(turns(HODRICK, false, with(&[])), None);
        assert_eq!(turns(HEYSEL, true, with(&[13_305_180])), None, "foi embora");
        assert_eq!(turns(1, true, with(&[])), None);
    }

    const ALBERT: u32 = 3_000_190;
    const CALLED: u32 = 13_005_700;
    const LEFT: u32 = 13_005_701;
    const HIS_BOSS: u32 = 13_000_800;

    #[test]
    fn a_helper_goes_home_after_the_boss_falls() {
        assert_eq!(now(with(&[CALLED])), [(ALBERT, true)]);
        assert_eq!(now(with(&[CALLED, HIS_BOSS])), [(ALBERT, true)]);
        assert_eq!(now(with(&[CALLED, HIS_BOSS, LEFT])), [(ALBERT, false)]);
        assert_eq!(turns(ALBERT, true, with(&[])), Some(CALLED));
        assert_eq!(turns(ALBERT, true, with(&[HIS_BOSS])), None);
        assert_eq!(
            turns(ALBERT, false, with(&[CALLED, HIS_BOSS])),
            Some(LEFT),
            "o chefe já caiu aqui também"
        );
    }

    #[test]
    fn a_helper_that_falls_here_is_said_to_have_left() {
        assert_eq!(fallen(&[ALBERT], with(&[CALLED])), [LEFT]);
        assert!(fallen(&[ALBERT], with(&[CALLED, LEFT])).is_empty());
        assert!(fallen(&[ALBERT], with(&[])).is_empty());
        assert!(fallen(&[HEYSEL], with(&[13_304_180])).is_empty(), "invasor");
    }

    #[test]
    fn nobody_is_in_the_list_twice() {
        for (i, a) in ALL.iter().enumerate() {
            let twin = |b: &Invader| a.entity == b.entity || a.calls == b.calls || a.gone == b.gone;
            assert!(!ALL[i + 1..].iter().any(twin), "{}", a.entity);
        }
    }
}

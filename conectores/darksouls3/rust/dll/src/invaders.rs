//! Os invasores que o jogo manda sozinho. Cada um já está no mapa dos dois jogos, desligado, e um roteiro só o liga no de quem está em brasa e
//! entra na área dele: o outro jogo ficava com ele invisível. Aqui a marca que o chama passa de um jogo para o outro, e é o roteiro de cada um
//! que o liga (`conectores/darksouls3/docs/MARCAS.md`).

use mb_loader::memory::{Memory, ProcessMemory};

use crate::flags::{self, Flags};
use crate::{objects, world};

struct Invader {
    /// O número dele nos roteiros.
    entity: u32,
    /// Chama; ele está aqui; já foi derrotado; já foi embora.
    calls: u32,
    here: u32,
    beaten: u32,
    gone: u32,
}

/// Os do roteiro comum `20005750`: a marca que o chama é a mesma que diz que ele está aqui.
const fn common(entity: u32, beaten: u32) -> Invader {
    Invader {
        entity,
        calls: beaten + 4_000,
        here: beaten + 4_000,
        beaten,
        gone: beaten + 5_000,
    }
}

const ALL: [Invader; 12] = [
    common(3_300_180, 13_300_180), // Heysel
    common(3_300_182, 13_300_182), // Heysel
    common(3_300_184, 13_300_184), // Sombra Pálida
    common(3_500_194, 13_500_194), // Kirk
    common(3_700_193, 13_700_193), // Creighton
    common(3_700_194, 13_700_194), // Sombra Pálida
    common(3_800_196, 13_800_196), // Tsorig
    common(3_900_192, 13_900_192), // Alva
    common(4_000_197, 14_000_197), // Kriemhild
    // Hodrick, que tem roteiros próprios nos dois mapas, e o invasor do mundo pintado de Ariandel.
    Invader {
        entity: 3_100_190,
        calls: 13_105_160,
        here: 13_105_161,
        beaten: 13_100_720,
        gone: 13_105_162,
    },
    Invader {
        entity: 3_300_170,
        calls: 13_305_160,
        here: 13_305_161,
        beaten: 13_300_160,
        gone: 13_305_162,
    },
    Invader {
        entity: 4_500_176,
        calls: 14_505_185,
        here: 14_505_186,
        beaten: 14_500_176,
        gone: 0,
    },
];

pub fn is_one(entity: u32) -> bool {
    ALL.iter().any(|i| i.entity == entity)
}

/// Os que estão aqui agora (verdadeiro) e os que foram embora vivos.
pub fn now(is_on: impl Fn(u32) -> Option<bool>) -> Vec<(u32, bool)> {
    let on = |id| is_on(id) == Some(true);
    let one = |i: &Invader| {
        if on(i.beaten) {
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
    if beaten || gone {
        return None;
    }
    match comes {
        true => (!here).then_some(i.calls),
        false => here.then_some(i.gone).filter(|id| *id != 0),
    }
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
    tracing::info!("invasor {entity}: {what} no jogo de um amigo, e aqui também");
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
}

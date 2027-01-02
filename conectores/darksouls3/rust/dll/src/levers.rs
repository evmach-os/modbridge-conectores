//! O que cada mapa guarda sem dizer que é uma porta: elevadores, pontes que giram, alavancas, paredes falsas, celas. As marcas foram lidas
//! nos roteiros dos mapas (`conectores/darksouls3/docs/MARCAS.md`).
//!
//! Os que vão e voltam obedecem à marca: o próprio roteiro espera que ela mude, e então toca o movimento. Os outros acontecem uma vez só; o
//! roteiro deles confere a marca ao começar, e por isso volta ao começo (`beaten`).

use std::sync::atomic::{AtomicU32, Ordering::*};

use mb_darksouls3_coop::Act;

/// Elevadores e pontes que giram: a marca diz de que lado estão.
const SWITCHES: [u32; 26] = [
    13_000_300, 13_000_310, 13_000_320, 13_000_330, 13_010_450, 13_010_460, 13_100_250, 13_200_400,
    13_300_405, 13_410_450, 13_410_460, 13_500_405, 13_500_406, 13_500_407, 13_500_420, 13_500_425,
    13_500_430, 13_700_410, 13_700_420, 13_700_500, 13_900_400, 13_900_405, 14_000_400, 14_500_510,
    15_100_510, 15_100_515,
];

/// O roteiro que põe cada um no lugar de partida na primeira visita da pessoa ao mapa. A marca com o número dele liga quando termina. Antes disso o
/// elevador ainda não está em lado nenhum, e o que o próprio jogo muda não é notícia para a sala.
const PLACED: [(u32, &[u32]); 9] = [
    (13_000_410, &[13_000_300, 13_000_310]),
    (13_100_200, &[13_100_250]),
    (13_300_400, &[13_300_405]),
    (13_500_400, &[13_500_405, 13_500_406, 13_500_407]),
    (13_500_410, &[13_500_420, 13_500_430]),
    (13_700_220, &[13_700_410]),
    (13_900_410, &[13_900_400, 13_900_405]),
    (14_000_401, &[14_000_400]),
    (15_100_519, &[15_100_510, 15_100_515]),
];

/// O elevador do Assentamento dos Mortos-Vivos. Nos outros a marca muda na partida; neste, só depois que a pessoa chega e sai da plataforma, e o
/// do amigo ficava parado até lá. O passo em que o roteiro dele está diz para onde ele vai.
const LATE: u32 = 13_100_250;
pub const LATE_SCRIPT: u32 = 13_105_210;
/// A próxima instrução, da animação de partida até a que grava a marca: ligada é embaixo.
const LEAVES_TOP: std::ops::RangeInclusive<u32> = 20..=37;
const LEAVES_BOTTOM: std::ops::RangeInclusive<u32> = 61..=78;
static STEP: AtomicU32 = AtomicU32::new(0);

/// O jogo vai avaliar o roteiro daquele elevador, parado aqui.
pub fn stepped(next: u32) {
    STEP.store(next, Release);
}

/// Só para as provas.
#[cfg(debug_assertions)]
pub fn step() -> u32 {
    STEP.load(Acquire)
}

/// O jogo está carregando.
pub fn forget() {
    stepped(0);
}

/// O lado para onde ele vai, ou o da marca, se está parado.
fn bound(id: u32, mark: bool, step: u32) -> bool {
    mark && !(id == LATE && LEAVES_BOTTOM.contains(&step))
        || id == LATE && LEAVES_TOP.contains(&step)
}

/// O que acontece uma vez só, por tipo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Door,
    Cell,
    Wall,
    Lever,
    Ladder,
    Bridge,
}

impl Kind {
    pub fn act(self) -> Act {
        match self {
            Self::Door => Act::Door,
            Self::Cell => Act::Cell,
            Self::Wall => Act::Wall,
            Self::Lever => Act::Lever,
            Self::Ladder => Act::Ladder,
            Self::Bridge => Act::Bridge,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Door => "Porta",
            Self::Cell => "Cela",
            Self::Wall => "Parede falsa",
            Self::Lever => "Alavanca",
            Self::Ladder => "Escada",
            Self::Bridge => "Ponte",
        }
    }
}

/// Ficam de fora as que o próprio jogo liga quando a pessoa chega ao mapa pela primeira vez (roteiros `13900465` e `13801200`: 14 celas e a ponte
/// das Catacumbas). Ninguém as abriu, e todos já as têm.
const ONCE: [(Kind, &[u32]); 6] = [
    (
        Kind::Door,
        &[
            13_000_405, 13_000_406, 13_000_450, 13_000_451, 13_000_452, 13_000_453, 13_000_455,
            13_010_550, 13_100_401, 13_100_402, 13_100_403, 13_100_404, 13_100_440, 13_410_595,
            13_500_460, 13_500_462, 13_700_430, 13_700_440, 13_700_450, 13_900_420, 13_900_425,
            13_900_430, 13_900_435, 13_900_440, 13_900_450, 13_900_550, 13_900_551, 14_000_410,
            14_000_425, 14_000_623, 14_500_550, 14_500_552, 14_500_554, 14_500_556, 15_100_610,
            15_100_612, 63_300_432,
        ],
    ),
    (
        Kind::Cell,
        &[
            13_900_503, 13_900_510, 13_900_513, 13_900_515, 13_900_520, 13_900_525, 13_900_530,
            13_900_532, 13_900_533, 13_900_534, 13_900_552, 13_900_553,
        ],
    ),
    (
        Kind::Wall,
        &[
            13_000_990, 13_010_310, 13_300_440, 13_410_490, 13_700_530, 13_700_531, 13_700_532,
            13_700_534, 13_700_535, 13_800_530, 13_800_531, 13_800_532, 13_800_533, 13_800_534,
            13_800_535, 13_800_536, 14_000_430, 14_000_431, 14_000_432, 14_000_433, 14_000_434,
            14_000_435, 14_500_640, 14_500_641, 15_000_560, 15_100_630, 15_100_631, 15_100_632,
            15_100_633, 15_100_634,
        ],
    ),
    (
        Kind::Lever,
        &[
            13_010_300, 13_200_410, 13_410_510, 13_410_511, 13_410_512, 13_410_513, 14_500_600,
            14_500_610, 64_500_630,
        ],
    ),
    (
        Kind::Ladder,
        &[13_410_520, 13_410_521, 13_500_490, 14_000_426, 15_000_580],
    ),
    (Kind::Bridge, &[14_500_540, 14_500_542]),
];

/// A fogueira do Santuário, acesa com a espada. O roteiro dela só confere a marca ao começar: sem voltar ao começo, quem recebeu a fogueira acesa do
/// amigo ainda gastaria a espada, com a cena inteira.
pub const SHRINE: u32 = 14_000_101;

/// O dragão da Muralha Alta pousou: o roteiro dele (`13005480`) espera por esta marca. A de ele ter ido embora (`13000481`) fica de fora: vinda antes
/// da hora, ele sumiria sem dar o prêmio. A vida dele, que é dividida, já o manda embora nos dois jogos.
pub const DRAGON: u32 = 13_000_480;

/// Um amigo ligou esta marca: há um roteiro a voltar ao começo?
pub fn restarts(id: u32) -> bool {
    id == SHRINE || kind_of(id).is_some()
}

pub fn switches() -> impl Iterator<Item = u32> {
    SWITCHES.into_iter()
}

/// O lado em que cada um está, dos mapas que a pessoa já visitou.
pub fn sides(is_on: impl Fn(u32) -> Option<bool>) -> Vec<(u32, bool)> {
    let placed = |id: &u32| {
        let by = PLACED.iter().find(|(_, all)| all.contains(id));
        by.is_none_or(|(by, _)| is_on(*by) == Some(true))
    };
    let all = switches().filter(placed);
    let step = STEP.load(Acquire);
    all.filter_map(|id| Some((id, bound(id, is_on(id)?, step))))
        .collect()
}

pub fn is_switch(id: u32) -> bool {
    switches().any(|s| s == id)
}

pub fn once() -> impl Iterator<Item = (u32, Kind)> {
    (ONCE.iter()).flat_map(|(kind, all)| all.iter().map(|id| (*id, *kind)))
}

/// `m40_00`: o mapa da peça. Só com ele aberto há o que mudar na hora; nos outros, a marca basta.
pub fn map_of(id: u32) -> String {
    format!("m{:02}_{:02}", id / 100_000 % 100, id / 10_000 % 10)
}

pub fn kind_of(id: u32) -> Option<Kind> {
    once().find(|(one, _)| *one == id).map(|(_, kind)| kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn a_lift_counts_only_after_the_first_visit() {
        let has = |all: &[(u32, bool)], id| all.iter().find(|s| s.0 == id).map(|s| s.1);
        let new = sides(|_| Some(false));
        assert_eq!(has(&new, 13_000_300), None);
        assert_eq!(has(&new, 13_700_500), Some(false), "este começa parado");
        let seen = sides(|id| Some([13_000_410, 13_000_300].contains(&id)));
        assert_eq!(has(&seen, 13_000_300), Some(true));
        assert_eq!(has(&seen, 13_000_310), Some(false));
        let all = PLACED.iter().flat_map(|(_, all)| *all);
        assert!(all.copied().all(is_switch));
    }

    #[test]
    fn each_mark_is_in_one_list_and_goes_to_the_save() {
        let all: Vec<u32> = switches().chain(once().map(|(id, _)| id)).collect();
        assert_eq!(all.iter().collect::<HashSet<_>>().len(), all.len());
        // O milhar zero é o das marcas que o jogo salva.
        assert!(all.iter().all(|id| id / 1000 % 10 == 0));
        assert!(is_switch(14_000_400) && kind_of(14_000_400).is_none());
        assert_eq!(kind_of(14_000_430), Some(Kind::Wall));
        assert!(restarts(SHRINE) && kind_of(SHRINE).is_none() && !all.contains(&SHRINE));
        assert!(!restarts(DRAGON), "o roteiro dele a vê na hora");
        assert_eq!(map_of(SHRINE), "m40_00");
        assert_eq!(map_of(15_110_800), "m51_01");
    }

    #[test]
    fn the_late_one_is_told_when_it_leaves() {
        assert!(bound(LATE, false, 21), "descendo, com a marca ainda antiga");
        assert!(!bound(LATE, true, 75), "subindo");
        assert!(!bound(LATE, false, 9) && bound(LATE, true, 50), "parado");
        assert!(!bound(13_000_300, false, 21), "os outros, pela marca");
    }
}

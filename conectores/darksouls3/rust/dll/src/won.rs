//! O que uma vitória liga além da derrota do chefe. O roteiro da luta liga três marcas juntas: a da derrota, uma `93xx` e uma `63xx`. A história
//! olha a segunda: é com a do Aldrich e a do Yhorm que o jogo leva a pessoa até a Dançarina (`conectores/darksouls3/docs/MARCAS.md`). Quem recebeu
//! a vitória de um amigo não passou por esse roteiro. Sem estas marcas, a campanha pararia ali.

use mb_loader::memory::ProcessMemory;

use crate::flags::{self, Flags};
use crate::{frame, objects};

/// A derrota de cada chefe e o número dele nas duas marcas.
const BOSSES: [(u32, u32); 25] = [
    (13_000_890, 0),
    (13_000_800, 1),
    (13_000_830, 2),
    (13_100_800, 3),
    (13_200_850, 4),
    (13_200_800, 5),
    (13_300_850, 6),
    (13_300_800, 7),
    (13_010_800, 8),
    (13_410_830, 9),
    (13_500_800, 11),
    (13_700_850, 13),
    (13_700_800, 14),
    (13_800_800, 15),
    (13_800_830, 17),
    (13_900_800, 18),
    (14_000_800, 19),
    (14_000_830, 20),
    (14_100_800, 21),
    (14_500_800, 22),
    (14_500_860, 23),
    (15_000_800, 24),
    (15_100_800, 25),
    (15_100_850, 26),
    (15_110_800, 27),
];

/// O que só alguns ligam. Com a do Aldrich, um efeito que o jogo dá à pessoa; com a da Alma das Cinzas, a escolha do fim: sem ela, não daria para
/// acender o fogo e terminar o jogo.
const MORE: [(u32, u32); 2] = [(13_700_800, 8_260), (14_100_800, 14_101_100)];

/// As que faltam: o chefe já caiu, e a marca não ligou.
fn missing(is_on: impl Fn(u32) -> Option<bool>) -> Vec<u32> {
    let won = BOSSES.iter().filter(|(boss, _)| is_on(*boss) == Some(true));
    let more = MORE.iter().filter(|(boss, _)| is_on(*boss) == Some(true));
    won.flat_map(|(_, n)| [9_300 + n, 6_300 + n])
        .chain(more.map(|(_, id)| *id))
        .filter(|id| is_on(*id) == Some(false))
        .collect()
}

fn opened() -> Option<Flags<'static, ProcessMemory>> {
    let (flags, field) = (objects::get(objects::FLAGS)?, objects::get(objects::FIELD)?);
    Flags::open(&ProcessMemory, flags, field)
}

/// Liga as que faltam. Vale também para quem recebeu a vitória numa versão que não fazia isto.
pub fn complete() {
    let look = || opened().map_or(vec![], |f| missing(|id| f.get(id)));
    let left = look();
    let Some(table) = objects::creator().filter(|_| !left.is_empty()) else {
        return;
    };
    let _ = frame::run(table, move || {
        let Some(flags) = opened() else {
            return;
        };
        for spot in missing(|id| flags.get(id))
            .into_iter()
            .filter_map(|id| flags.find(id))
        {
            // SAFETY: achada agora, neste processo e neste quadro, com a partida aberta.
            unsafe { flags::set(spot, true) };
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_victory_brings_its_other_marks() {
        let numbers: std::collections::HashSet<_> = BOSSES.iter().map(|b| b.1).collect();
        assert_eq!(numbers.len(), BOSSES.len());
        for (boss, _) in crate::flags::BOSSES {
            let owed = missing(|id| Some(id == boss));
            let more = MORE.iter().filter(|m| m.0 == boss).count();
            assert_eq!(owed.len(), 2 + more, "{boss}");
            let all = |id| Some(id == boss || owed.contains(&id));
            assert!(missing(all).is_empty(), "uma vez só");
        }
        // Os dois Lordes que o caminho até a Dançarina espera.
        assert_eq!(missing(|id| Some(id == 13_700_800)), [9_314, 6_314, 8_260]);
        assert_eq!(missing(|id| Some(id == 13_900_800)), [9_318, 6_318]);
        let end = missing(|id| Some(id == 14_100_800));
        assert!(end.contains(&14_101_100), "a escolha do fim do jogo");
        assert!(missing(|_| Some(false)).is_empty() && missing(|_| None).is_empty());
    }
}

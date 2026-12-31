//! Os personagens da história. Cada um tem vinte marcas seguidas: quinze dizem em que ponto da história dele o mundo está, e só uma fica
//! ligada; cinco dizem como ele está com a pessoa, e uma dessas é a de morto. Lido nos roteiros dos mapas (`conectores/darksouls3/docs/MARCAS.md`).
//!
//! A sala divide o ponto da história e a morte. A raiva de um personagem, que passa, é de cada um.

use std::ops::Range;

/// A primeira marca de cada personagem.
const PEOPLE: [u32; 39] = [
    1000, 1020, 1040, 1060, 1080, 1100, 1120, 1140, 1160, 1180, 1200, 1220, 1240, 1260, 1280, 1300,
    1340, 1360, 1380, 1400, 1420, 1460, 1480, 1500, 1560, 1580, 1600, 1620, 1640, 1660, 1680, 1700,
    1720, 1780, 1800, 1820, 1860, 1880, 1900,
];
/// Quem só tem as cinco do humor.
const MOODS: [u32; 4] = [1840, 1845, 1850, 1950];
const STAGES: u32 = 15;
const MOOD: u32 = 5;
/// A de morto, entre as cinco.
const DEAD: u32 = 3;
/// De quem é cada morte: lido no jogo, da peça do mapa ao texto do nome.
const NAMES: [(u32, u32); 18] = [
    (1058, 4_000),
    (1078, 5_000),
    (1118, 7_000),
    (1138, 8_000),
    (1158, 9_000),
    (1218, 12_000),
    (1238, 13_000),
    (1258, 14_000),
    (1278, 15_000),
    (1298, 16_000),
    (1318, 17_000),
    (1358, 19_000),
    (1378, 20_000),
    (1398, 21_000),
    (1438, 23_000),
    (1498, 25_000),
    (1598, 120_000),
    (1618, 11_000),
];
/// Quatro moradores do Santuário que voltam depois de mortos: a Guardiã do Fogo, Ludleth, André e a Serva. O próprio roteiro desfaz a morte dos
/// dois primeiros ao carregar, e os outros voltam bravos: com a morte vinda de fora, isso aconteceria sem ninguém ter batido neles.
const COME_BACK: [u32; 4] = [1018, 1038, 1178, 1198];

/// As marcas do mesmo personagem de que só uma fica ligada. `None` = não é da história, ou não se divide.
pub fn group(id: u32) -> Option<Range<u32>> {
    let stage = PEOPLE.iter().map(|p| *p..*p + STAGES);
    let mood = PEOPLE.iter().map(|p| p + STAGES).chain(MOODS);
    let mood = mood.map(|p| p..p + MOOD);
    let mood = mood.filter(|r| !COME_BACK.contains(&(r.start + DEAD)));
    (stage.chain(mood.filter(|r| id == r.start + DEAD))).find(|r| r.contains(&id))
}

pub fn is_death(id: u32) -> bool {
    group(id).is_some_and(|r| r.end - r.start == MOOD)
}

/// O texto com o nome de quem esta morte é, nos nomes do jogo.
pub fn name_of(death: u32) -> Option<u32> {
    NAMES.iter().find(|(id, _)| *id == death).map(|(_, n)| *n)
}

/// Todas as que a sala divide.
pub fn all() -> impl Iterator<Item = u32> {
    (1000..2000).filter(|id| group(*id).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_stage_and_the_death_are_shared() {
        assert_eq!(group(1204), Some(1200..1215));
        assert_eq!(group(1218), Some(1215..1220));
        assert!(is_death(1218) && !is_death(1204) && is_death(1953));
        // A raiva é de cada um; e este número não é de ninguém.
        for id in [
            1215, 1216, 1217, 1219, 1320, 999, 2000, 1951, 1018, 1038, 1178, 1198,
        ] {
            assert_eq!(group(id), None, "{id}");
        }
        assert!(NAMES.iter().all(|(id, _)| is_death(*id)));
        assert_eq!(name_of(1218), Some(12_000));
        assert_eq!(all().count(), 39 * 16 + 4 - 4);
    }
}

//! As marcas de evento do jogo: o que já aconteceu na partida. Chefe derrotado, fogueira acesa, porta aberta: cada coisa é um número, e a
//! marca dela está ligada ou não. A conta que leva do número ao lugar dele é a do próprio jogo (`conectores/darksouls3/docs/MARCAS.md`).

use std::collections::HashMap;

use mb_loader::memory::{Memory, i32_at, u32_at, u64_at};

// O objeto das marcas: pronto para uso, e os grupos (o primeiro algarismo dos oito).
const READY: u64 = 0x228;
const GROUPS: u64 = 0x218;
const GROUP: u64 = 0x18;
/// Em cada grupo, um lugar por mapa, e nele dez milhares.
const PLACE: u64 = 0xA8;
const THOUSAND: u64 = 16;
// As áreas do jogo (`FieldArea`), e os mapas de cada uma.
const FIELD_OWNER: u64 = 0x10;
const OWNER_AREAS: u64 = 0x08;
const AREA: usize = 0x38;
const AREA_NUMBER: usize = 0x0B;
const AREA_MAPS: usize = 0x20;
const AREA_LIST: usize = 0x28;
const MAP: usize = 0x70;
const MAP_CODE: usize = 0x08;
const MAP_PLACE: usize = 0x20;
const MANY: u32 = 256;

/// Um lugar para ligar ou desligar: a palavra e o bit dela.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub at: u64,
    pub bit: u32,
}

/// As marcas da partida aberta. Vale enquanto ela estiver aberta: abra de novo a cada consulta.
pub struct Flags<'a, M> {
    m: &'a M,
    man: u64,
    /// De área e parte do mapa para o lugar nos grupos.
    maps: HashMap<(u32, u32), u64>,
}

impl<'a, M: Memory> Flags<'a, M> {
    /// `None` = sem partida, ou carregando.
    pub fn open(m: &'a M, man: u64, field: u64) -> Option<Self> {
        m.array::<1>(man + READY).filter(|[ready]| *ready != 0)?;
        let owner = m.ptr(field + FIELD_OWNER)?;
        let areas = m.u32(owner + OWNER_AREAS).filter(|n| *n <= MANY)?;
        let areas = m.block(m.ptr(owner + OWNER_AREAS + 8)?, areas as usize * AREA)?;
        let mut maps = HashMap::new();
        for area in areas.as_chunks::<AREA>().0 {
            let count = usize::from(area[AREA_MAPS]);
            let list = u64_at(area, AREA_LIST).filter(|_| count > 0);
            let list = list.and_then(|at| m.block(at, count * MAP));
            for map in list.unwrap_or_default().as_chunks::<MAP>().0 {
                let [_, _, part, number] = u32_at(map, MAP_CODE)?.to_le_bytes();
                let place = i32_at(map, MAP_PLACE).and_then(|p| u64::try_from(p + 1).ok());
                if let Some(place) = place.filter(|_| number == area[AREA_NUMBER]) {
                    maps.insert((number.into(), part.into()), place);
                }
            }
        }
        Some(Self { m, man, maps })
    }

    pub fn find(&self, id: u32) -> Option<Spot> {
        let (area, part) = (id / 100_000 % 100, id / 10_000 % 10);
        // Sem mapa: vale no jogo inteiro.
        let place = if area >= 90 || area + part == 0 {
            0
        } else {
            *self.maps.get(&(area, part))?
        };
        let groups = self.m.ptr(self.man + GROUPS)?;
        let group = self
            .m
            .ptr(groups + u64::from(id / 10_000_000 % 10) * GROUP)?;
        let thousand = u64::from(id / 1000 % 10) * THOUSAND;
        let words = self.m.ptr(group + place * PLACE + thousand)?;
        let n = id % 1000;
        Some(Spot {
            at: words + u64::from(n / 32 * 4),
            bit: 31 - n % 32,
        })
    }

    /// `None` = o jogo não tem essa marca.
    pub fn get(&self, id: u32) -> Option<bool> {
        let spot = self.find(id)?;
        Some(self.m.u32(spot.at)? >> spot.bit & 1 == 1)
    }
}

/// Liga ou desliga na memória do próprio jogo, sem perder o que ele mudou ao mesmo tempo nas marcas vizinhas.
///
/// # Safety
/// `spot` acabou de vir de [`Flags::find`], neste processo, com a mesma partida aberta.
pub unsafe fn set(spot: Spot, on: bool) {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    let at = std::ptr::with_exposed_provenance_mut::<u32>(spot.at as usize);
    // SAFETY: palavra alinhada e viva, por contrato.
    let word = unsafe { AtomicU32::from_ptr(at) };
    let mask = 1 << spot.bit;
    if on {
        word.fetch_or(mask, Relaxed);
    } else {
        word.fetch_and(!mask, Relaxed);
    }
}

/// Os chefes: a marca que liga na derrota e o código do nome deles.
pub const BOSSES: [(u32, u32); 25] = [
    (14_000_800, 905_110), // Iudex Gundyr
    (13_000_800, 902_240), // Vordt do Vale Boreal
    (13_100_800, 905_180), // Grande Madeira Apodrecida
    (13_300_850, 901_320), // Sábio de Cristal
    (13_300_800, 903_040), // Vigilantes do Abismo
    (13_500_800, 905_220), // Diáconos das Profundezas
    (13_800_800, 905_160), // Alto Lorde Wolnir
    (13_800_830, 903_050), // Antigo Rei Demônio
    (13_700_850, 905_140), // Pontífice Sulyvahn
    (13_900_800, 905_260), // Yhorm, o Gigante
    (13_700_800, 905_150), // Aldrich, o Devorador de Deuses
    (13_000_890, 905_270), // Dançarina do Vale Boreal
    (13_010_800, 903_160), // Armadura do Matador de Dragões
    (13_000_830, 902_090), // Oceiros, o Rei Decaído
    (14_000_830, 905_115), // Campeão Gundyr
    (13_410_830, 905_251), // Lothric, Príncipe Mais Jovem
    (13_200_800, 903_140), // Wyvern Ancião
    (13_200_850, 905_010), // Rei Sem Nome
    (14_100_800, 905_280), // Alma das Cinzas
    (14_500_800, 906_020), // Irmã Friede
    (14_500_860, 906_030), // Grande lobo guardião de túmulo
    (15_000_800, 905_022), // Príncipe Demônio
    (15_100_800, 45_000),  // Meialuz, lança da igreja
    (15_100_850, 906_210), // Midir, o Devorador da Escuridão
    (15_110_800, 906_200), // Gael, o Cavaleiro Escravo
];

/// É do modelo deste chefe quem tem este tipo? O código do nome traz o número do modelo: 902240 é o c2240, de tipo 224000.
pub fn is_boss(flag: u32, kind: u32) -> bool {
    let boss = BOSSES.iter().find(|(id, _)| *id == flag);
    let model = boss.and_then(|(_, name)| name.checked_sub(900_000));
    model.is_some_and(|n| n / 10 == kind / 1000)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use mb_loader::fake::{BASE, Fake};

    pub const MAN: u64 = BASE + 0x100;
    pub const FIELD: u64 = BASE + 0x400;
    const WORDS: u64 = BASE + 0x3000;

    /// O mapa 40-0 no segundo lugar, e o que vale no jogo inteiro no primeiro.
    pub fn world(m: &Fake) {
        m.put(MAN + READY, &[1]);
        let (owner, areas, maps) = (BASE + 0x500, BASE + 0x600, BASE + 0x700);
        m.pointer(FIELD + FIELD_OWNER, owner);
        m.number(owner + OWNER_AREAS, 2);
        m.pointer(owner + OWNER_AREAS + 8, areas);
        let area = areas + AREA as u64;
        m.put(area + AREA_NUMBER as u64, &[40]);
        m.put(area + AREA_MAPS as u64, &[1]);
        m.pointer(area + AREA_LIST as u64, maps);
        m.put(maps + MAP_CODE as u64, &[0, 0, 0, 40]);
        m.number(maps + MAP_PLACE as u64, 0);
        let (groups, group) = (BASE + 0x800, BASE + 0x1000);
        m.pointer(MAN + GROUPS, groups);
        m.pointer(groups + GROUP, group);
        m.pointer(groups, group + 0x800);
        for thousand in 0..10 {
            let to = WORDS + thousand * 0x80;
            m.pointer(group + PLACE + thousand * THOUSAND, to);
            m.pointer(group + 0x800 + thousand * THOUSAND, to + 0x800);
        }
    }

    pub fn turn(m: &Fake, id: u32, on: bool) {
        let spot = Flags::open(m, MAN, FIELD).unwrap().find(id).unwrap();
        let old = m.u32(spot.at).unwrap() & !(1 << spot.bit);
        m.number(spot.at, (old | u32::from(on) << spot.bit) as i32);
    }

    #[test]
    fn a_number_leads_to_its_bit() {
        let m = Fake::new(0x5000);
        assert!(Flags::open(&m, MAN, FIELD).is_none());
        world(&m);
        let flags = Flags::open(&m, MAN, FIELD).unwrap();
        let at = |id| flags.find(id).map(|s| (s.at - WORDS, s.bit));
        assert_eq!(at(14_000_001), Some((0, 30)));
        assert_eq!(at(14_000_800), Some((25 * 4, 31)));
        assert_eq!(at(14_005_103), Some((5 * 0x80 + 3 * 4, 24)));
        // Sem mapa.
        assert_eq!(at(6_001), Some((0x800 + 6 * 0x80, 30)));
        // Um mapa e um grupo que o jogo não tem.
        assert_eq!((at(13_100_800), at(34_000_001)), (None, None));
        assert_eq!(flags.get(14_000_800), Some(false));
        turn(&m, 14_000_800, true);
        assert_eq!(flags.get(14_000_800), Some(true));
        assert_eq!(flags.get(14_000_801), Some(false));
    }

    #[test]
    fn writing_keeps_the_neighbors() {
        let mut word = 0b1010_u32;
        let at = (&raw mut word).expose_provenance() as u64;
        // SAFETY: a palavra é deste teste.
        unsafe {
            set(Spot { at, bit: 0 }, true);
            set(Spot { at, bit: 3 }, false);
        }
        assert_eq!(word, 0b0011);
    }

    #[test]
    fn a_boss_is_known_by_its_model() {
        assert!(is_boss(13_000_800, 224_000) && is_boss(14_000_800, 511_000));
        assert!(!is_boss(13_000_800, 511_000) && !is_boss(1, 224_000));
        assert!(!is_boss(15_100_800, 0), "a Meialuz não tem modelo próprio");
    }
}

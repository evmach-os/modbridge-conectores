//! O chefe que só sumiu da arena daqui, porque um amigo o derrotou, termina como numa vitória: a mensagem na tela e o braseiro. É a função
//! que o roteiro da queda dele chama (`conectores/darksouls3/docs/MARCAS.md`). Ela também dá as almas dele, uns 8 s
//! depois, quando a mensagem sai: `souls.rs` as entrega na hora, uma vez só.

use mb_loader::memory::{Memory, ProcessMemory, module_base};

use crate::{frame, objects};

/// Avisa o jogo de algo que aconteceu: (quem avisa, o quê, a entidade, a mensagem).
const TELL: u64 = 0x47_E3D0;
const TELL_CODE: [u8; 16] = [
    0x48, 0x83, 0xEC, 0x38, 0x44, 0x89, 0x4C, 0x24, 0x20, 0x45, 0x8B, 0xC8, 0x44, 0x8B, 0xC2, 0xBA,
];
/// O que avisa: a variável com quem o guarda, e o lugar nele.
const TELLER_OWNER: u64 = 0x475_1B08;
const TELLER: u64 = 0x08;
const BOSS_FELL: u32 = 4050;

/// "Herdeiro do Fogo destruído" e "Lorde das Cinzas caído".
const HEIR: u32 = 1;
const LORD: u32 = 22;
/// A marca dos que são lordes.
const LORDS: [u32; 5] = [13_300_800, 13_700_800, 13_900_800, 14_100_800, 13_410_830];
/// Quem o roteiro da queda nomeia, quando não é a marca menos dez milhões: marca e entidade.
const OTHERS: [(u32, u32); 4] = [
    (13_000_890, 3_000_899),
    (13_200_850, 3_200_851),
    (13_300_800, 3_300_801),
    (15_000_800, 5_000_801),
];

type Tell = unsafe extern "system" fn(u64, u32, u32, u32) -> u8;

/// A entidade e a mensagem da vitória sobre o chefe desta marca, como nos roteiros do jogo.
fn of(mark: u32) -> (u32, u32) {
    let other = OTHERS.iter().find(|(m, _)| *m == mark);
    let entity = other.map_or(mark.saturating_sub(10_000_000), |(_, e)| *e);
    let message = if LORDS.contains(&mark) { LORD } else { HEIR };
    (entity, message)
}

/// A entidade que o jogo nomeia quando este chefe cai.
pub fn entity(mark: u32) -> u32 {
    of(mark).0
}

/// Mostra a vitória sobre este chefe, num quadro do jogo.
pub fn show(mark: u32) {
    let Some(table) = objects::creator() else {
        return;
    };
    let (entity, message) = of(mark);
    let done = frame::run(table, move || {
        let (m, base) = (&ProcessMemory, module_base());
        let who = m.ptr(base + TELLER_OWNER).and_then(|o| m.ptr(o + TELLER));
        let Some(who) = who.filter(|_| m.array(base + TELL) == Some(TELL_CODE)) else {
            return false;
        };
        // SAFETY: a função foi conferida pelo código dela, e isto é um quadro do jogo, com quem avisa vivo agora.
        unsafe {
            std::mem::transmute::<usize, Tell>((base + TELL) as usize)(
                who, BOSS_FELL, entity, message,
            )
        };
        true
    });
    if done != Ok(true) {
        tracing::warn!("chefe {mark}: sem a mensagem de vitória");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_boss_is_named_as_in_its_own_script() {
        assert_eq!(of(13_000_800), (3_000_800, HEIR));
        assert_eq!(of(13_000_890), (3_000_899, HEIR));
        assert_eq!(of(13_900_800), (3_900_800, LORD));
        assert_eq!(of(13_300_800), (3_300_801, LORD));
        let known = crate::flags::BOSSES.map(|b| b.0);
        let ours = LORDS.into_iter().chain(OTHERS.map(|o| o.0));
        assert!(ours.into_iter().all(|m| known.contains(&m)));
    }
}

//! O chefe que só acorda com um gesto de alguém: tirar a espada do Iudex Gundyr. O roteiro do mapa espera uma marca e, com ela ligada e o
//! chefe de pé, mostra a barra de vida e começa a luta. Quem o põe de pé é a animação do gesto; quando o gesto foi do amigo, ela é pedida
//! aqui. E só com a pessoa dentro da arena: antes disso, a névoa se fecharia com ela do lado de fora, e a barra apareceria longe da luta.
//!
//! Os outros chefes começam sozinhos quando a pessoa entra na arena deles, no mundo dela, ou por uma cena, e não passam por aqui
//! (`conectores/darksouls3/docs/MARCAS.md`). O sino do Rei Sem Nome também não: só com a marca dele, o chão da arena não aparece.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Uma caixa do mapa: o meio do chão dela, o giro, a largura, o fundo e a altura.
struct Room {
    floor: [f32; 3],
    yaw: f32,
    size: [f32; 3],
}

/// Quem o gesto da pessoa levantaria.
pub struct Rise {
    /// O tipo dele nas tabelas do jogo.
    pub kind: u32,
    pub animation: i32,
    /// A marca que o roteiro liga com ele de pé: a luta começou.
    started: u32,
}

pub struct Wake {
    /// A marca que o acorda.
    pub flag: u32,
    /// A marca da derrota e o código do nome dele, como em [`crate::flags::BOSSES`].
    pub boss: u32,
    pub name: u32,
    pub rise: Rise,
    room: Room,
}

pub static WAKES: [Wake; 1] = [Wake {
    flag: 14_000_802,
    boss: 14_000_800,
    name: 905_110,
    rise: Rise {
        kind: 511_000,
        animation: 20_002,
        started: 14_000_801,
    },
    // A região 4002805 do mapa: é por ela que o jogo sabe que a pessoa está na sala deste chefe.
    room: Room {
        floor: [137.005, -74.19, 600.302],
        yaw: 3.525_565,
        size: [81.4, 83.4, 15.0],
    },
}];

/// Os que um amigo já acordou, à espera de a pessoa entrar, e o personagem com que ela estava.
static WAITING: Mutex<Vec<(u32, String)>> = Mutex::new(Vec::new());

/// Quem está se levantando, e desde quando.
static RISING: Mutex<Option<(&Rise, Instant)>> = Mutex::new(None);
/// Ele leva uns 4 s, e às vezes é preciso pedir de novo. Passado isto, desistimos.
const RISE: Duration = Duration::from_secs(15);

fn rising() -> MutexGuard<'static, Option<(&'static Rise, Instant)>> {
    RISING.lock().unwrap_or_else(PoisonError::into_inner)
}

fn waiting() -> MutexGuard<'static, Vec<(u32, String)>> {
    WAITING.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Room {
    fn has(&self, at: [f32; 3]) -> bool {
        let [x, y, z] = std::array::from_fn(|i| at[i] - self.floor[i]);
        let (sin, cos) = self.yaw.sin_cos();
        let [width, depth, height] = self.size;
        (x * cos - z * sin).abs() <= width / 2.0
            && (x * sin + z * cos).abs() <= depth / 2.0
            && (0.0..=height).contains(&y)
    }
}

/// Um amigo ligou esta marca. `true` = ela é das que esperam a pessoa, que joga com `who`.
pub fn ask(flag: u32, who: &str) -> bool {
    let ours = WAKES.iter().any(|w| w.flag == flag);
    let mut all = waiting();
    if ours && !all.iter().any(|(f, _)| *f == flag) {
        all.push((flag, who.into()));
    }
    ours
}

/// Para a sala, o que espera já está feito: ligado depois, não é novidade desta pessoa.
pub fn is_waiting(flag: u32) -> bool {
    waiting().iter().any(|(f, _)| *f == flag)
}

pub fn any() -> bool {
    !waiting().is_empty() || rising().is_some()
}

/// Quem ainda não lutou e não está fazendo a animação de se levantar. O roteiro, ao pô-lo de joelhos, pode ter passado por cima do pedido.
pub fn to_raise() -> Option<&'static Rise> {
    let (rise, since) = (*rising())?;
    (since.elapsed() < RISE).then_some(rise)
}

/// Este tipo de inimigo está se levantando: interrompido no meio, a luta não começaria, e nenhum golpe tiraria vida dele.
pub fn is_rising(kind: u32) -> bool {
    rising().is_some_and(|(w, since)| w.kind == kind && since.elapsed() < RISE)
}

/// Os que podem acordar agora, com a pessoa em `at`. `is_on` = a marca está ligada. Com outro personagem, o que esperava já não vale.
pub fn ready(who: &str, at: [f32; 3], is_on: impl Fn(u32) -> bool) -> Vec<&'static Wake> {
    let mut now = Vec::new();
    rising().take_if(|(w, since)| is_on(w.started) || since.elapsed() >= RISE);
    waiting().retain(|(flag, owner)| {
        let wake = WAKES.iter().find(|w| w.flag == *flag);
        let Some(wake) = wake.filter(|_| owner == who) else {
            return false;
        };
        if is_on(wake.flag) || is_on(wake.boss) {
            return false;
        }
        let fine = wake.room.has(at);
        if fine {
            now.push(wake);
            *rising() = Some((&wake.rise, Instant::now()));
        }
        !fine
    });
    now
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_boss_wakes_only_with_the_person_inside() {
        let (inside, door, bonfire) = (
            [140.9, -68.9, 593.5],
            [124.0, -65.0, 555.0],
            [103.4, -49.5, 506.9],
        );
        assert!(!ask(14_000_800, "a") && ask(14_000_802, "a") && ask(14_000_802, "a"));
        assert!(is_waiting(14_000_802) && any());
        for outside in [door, bonfire, [140.9, -50.0, 593.5]] {
            assert!(ready("a", outside, |_| false).is_empty());
        }
        let woken = ready("a", inside, |_| false);
        assert_eq!(
            woken.iter().map(|w| w.flag).collect::<Vec<_>>(),
            [14_000_802]
        );
        // Ninguém mexe nele até a luta começar.
        assert!(any() && is_rising(511_000) && !is_rising(143_000));
        ready("a", inside, |id| id == 14_000_801);
        assert!(!any() && !is_rising(511_000));
        // Já derrotado aqui: nada a acordar.
        ask(14_000_802, "a");
        assert!(ready("a", inside, |id| id == 14_000_800).is_empty() && !any());
        ask(14_000_802, "a");
        assert!(ready("b", inside, |_| false).is_empty() && !any());
    }
}

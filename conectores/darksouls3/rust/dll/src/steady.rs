//! Em VR, o giro da vista é só da pessoa: do analógico direito, da cabeça e da mira travada. A câmera do jogo que segue o personagem
//! (`ChrExFollowCam`) fica um pouco para trás quando ele anda, e por isso gira em volta dele; perto de uma parede, também gira sozinha para
//! sair dela. Logo depois de a pessoa mexer no analógico, ela acompanha o personagem sem girar, por um tempo que o jogo conta: aqui, esse tempo
//! não acaba. Os endereços estão em `docs/MARCAS.md`.

use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering::*};

use mb_loader::memory::{Memory, ProcessMemory, module_base};

/// Na câmera da área: a que segue o personagem, e a classe dela.
const FOLLOWS: u64 = 0x60;
const FOLLOWS_TABLE: u64 = 0x279_DAD0;
/// Nela: quanto ela alcança do lugar certo em cada quadro (1 = tudo), por quanto tempo ainda, e por quanto tempo anda o mesmo que o personagem.
const REACH: u64 = 0x130;
const REACH_LEFT: u64 = 0x134;
const ALONG_LEFT: u64 = 0x168;
/// A mira está travada em alguém: quem gira a câmera é ela.
const LOCKED: u64 = 0x2B0;
/// Em segundos; renovado a cada quadro.
const LASTS: f32 = 1.0;

/// Sair sozinha de perto das paredes: uma escolha do jogo inteiro.
const LEAVES_WALLS: u64 = 0x455_BA10;
static WALLS: AtomicBool = AtomicBool::new(false);

/// Só nos testes: deixa a câmera como a do jogo, para comparar.
pub static LOOSE: AtomicBool = AtomicBool::new(false);

static ON_TARGET: AtomicBool = AtomicBool::new(false);

/// Em VR, a mira está travada em alguém?
pub fn is_locked() -> bool {
    ON_TARGET.load(Acquire)
}

/// O que gravar na câmera que segue o personagem. Com a mira travada, nada.
fn writes<M: Memory>(m: &M, camera: u64, table: u64) -> Option<Vec<(u64, f32)>> {
    let follows = m.ptr(camera + FOLLOWS)?;
    if m.ptr(follows) != Some(table) {
        return None;
    }
    if m.array::<1>(follows + LOCKED)? != [0] {
        return Some(Vec::new());
    }
    Some(vec![
        (follows + REACH, 1.0),
        (follows + REACH_LEFT, LASTS),
        (follows + ALONG_LEFT, LASTS),
    ])
}

/// A cada quadro do jogo, na linha de execução dele. `camera` = a da área; `None` = fora do VR, tudo como no jogo.
pub fn hold(m: &ProcessMemory, camera: Option<u64>) {
    let camera = camera.filter(|_| !LOOSE.load(Relaxed));
    let walls = module_base() + LEAVES_WALLS;
    let Some(camera) = camera else {
        if WALLS.swap(false, AcqRel) {
            m.write(walls, &[1]);
        }
        return;
    };
    let Some(all) = writes(m, camera, module_base() + FOLLOWS_TABLE) else {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            tracing::warn!("a vista pode girar sozinha: não achei a câmera que segue o personagem")
        });
        return;
    };
    // Travada, não há o que gravar.
    ON_TARGET.store(all.is_empty(), Release);
    for (at, v) in all {
        m.write(at, &v.to_le_bytes());
    }
    if m.array(walls) == Some([1u8]) {
        m.write(walls, &[0]);
        WALLS.store(true, Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_loader::fake::{BASE, Fake};

    #[test]
    fn only_the_following_camera_is_held_and_not_while_locked() {
        let m = Fake::new(0x1000);
        let (camera, follows, table) = (BASE, BASE + 0x100, BASE + 0x800);
        m.pointer(camera + FOLLOWS, follows);
        assert_eq!(writes(&m, camera, table), None, "outra classe");
        m.pointer(follows, table);
        let all = writes(&m, camera, table).unwrap();
        assert!(all.contains(&(follows + ALONG_LEFT, LASTS)) && all.len() == 3);
        m.put(follows + LOCKED, &[1]);
        assert_eq!(writes(&m, camera, table), Some(Vec::new()));
    }
}

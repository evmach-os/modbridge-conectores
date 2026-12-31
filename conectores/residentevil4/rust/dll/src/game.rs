//! O estado da partida, lido da memória do jogo.

use mb_loader::memory::{Memory, ProcessMemory, is_object_address, module_base};

use mb_third_person::quick::Stance;

use crate::places::{self, body, camera, state};

/// Quem a pessoa controla, como está agora.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Body {
    pub position: [f32; 3],
    pub yaw: f32,
    pub doing: [u8; 4],
}

impl Body {
    /// Parado, andando ou correndo: é quando a pessoa manda no corpo. Preso, atingido ou numa escada, quem manda é o jogo.
    pub fn free(&self) -> bool {
        self.doing[0] == 0 && matches!(self.doing[1], 0 | 1 | 3)
    }

    pub fn stance(&self) -> Stance {
        match self.doing {
            // Subindo, ou guardando a faca.
            [0, 6 | 0xB, 0, _] | [0, 0xB, 3, _] => Stance::Raising,
            [0, 6, 4, _] => Stance::Reloading,
            [0, 6 | 0xB, 2, _] => Stance::Striking,
            [0, 6 | 0xB, ..] => Stance::Ready,
            _ if self.free() => Stance::Down,
            _ => Stance::Busy,
        }
    }

    /// No barco: quem dirige, mira o arpão e segura a câmera é o jogo.
    pub fn riding(&self) -> bool {
        self.doing[0] == 0 && self.doing[1] == body::RIDING
    }

    /// Com a arma ou a faca na mão, pronto para usar.
    pub fn aiming(&self) -> bool {
        self.doing[0] == 0 && matches!(self.doing[1], 6 | 0xB)
    }
}

pub fn floats<const N: usize>(at: u64) -> Option<[f32; N]> {
    let mut out = [0.0; N];
    for (i, v) in out.iter_mut().enumerate() {
        *v = f32::from_bits(ProcessMemory.u32(at + i as u64 * 4)?);
    }
    Some(out)
}

/// O endereço de quem a pessoa controla, com uma partida aberta.
pub fn player() -> Option<u64> {
    let at = u64::from(ProcessMemory.u32(module_base() + places::PLAYER)?);
    is_object_address(at).then_some(at)
}

pub fn body() -> Option<Body> {
    let at = player()?;
    Some(Body {
        position: floats(at + body::POSITION)?,
        yaw: floats::<1>(at + body::YAW)?[0],
        doing: ProcessMemory.array(at + body::DOING)?,
    })
}

/// A dificuldade que o jogo ajusta sozinho, a partir da escolhida, de 0 a 1.
pub fn hardness() -> f32 {
    let game = ProcessMemory.u32(module_base() + places::GAME);
    let points = game.and_then(|g| ProcessMemory.u32(u64::from(g) + state::HARDNESS));
    points.map_or(0.0, |p| (p as f32 / 10_999.0).min(1.0))
}

/// Quanto durou o quadro, em segundos.
pub fn frame_time() -> f32 {
    let game = ProcessMemory
        .u32(module_base() + places::GAME)
        .map(u64::from);
    let time = game.and_then(|g| floats::<1>(g + state::TIME));
    let frames = time.map_or(1.0, |[t]| t);
    if frames > 0.0 && frames < 10.0 {
        frames / 30.0
    } else {
        1.0 / 30.0
    }
}

/// Troca o que está apertado; o que não estava antes, `before`, conta como apertado agora.
pub fn hold(keys: u32, before: u32) {
    let base = module_base();
    let was = held();
    let pressed = ProcessMemory
        .u32(base + places::PRESSED)
        .unwrap_or_default();
    // Só mexe no que mudou: o resto é como o jogo juntou.
    let changed = was ^ keys;
    let pressed = (pressed & !changed) | (keys & changed & !before);
    ProcessMemory.write(base + places::HELD, &keys.to_ne_bytes());
    ProcessMemory.write(base + places::PRESSED, &pressed.to_ne_bytes());
}

/// O que está apertado, na parte que nos interessa.
pub fn held() -> u32 {
    ProcessMemory
        .u32(module_base() + places::HELD)
        .unwrap_or_default()
}

/// A câmera do jogo: qual é, e `[olho, alvo, inclinação, abertura]`.
pub fn camera() -> Option<(u8, [f32; 8])> {
    let at = module_base() + places::CAMERA;
    let [mode] = ProcessMemory.array(at + camera::MODE)?;
    Some((mode, floats(at + camera::POINT)?))
}

/// O olho e o alvo da luneta, com ela aberta.
pub fn scope() -> Option<([f32; 3], [f32; 3])> {
    let (mode, [a, b, c, d, e, f, ..]) = camera()?;
    (camera::SCOPE.contains(&mode) && body()?.aiming()).then_some(([a, b, c], [d, e, f]))
}

/// Olho, alvo, inclinação e abertura, num lugar da memória.
pub fn point(at: u64) -> Option<[f32; 8]> {
    floats(at)
}

pub fn three(at: u64) -> Option<[f32; 3]> {
    floats(at)
}

pub fn write(at: u64, values: &[f32]) -> bool {
    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_ne_bytes()).collect();
    ProcessMemory.write(at, &bytes)
}

pub fn number(at: u64, value: u32) {
    if ProcessMemory.u32(at) != Some(value) {
        ProcessMemory.write(at, &value.to_ne_bytes());
    }
}

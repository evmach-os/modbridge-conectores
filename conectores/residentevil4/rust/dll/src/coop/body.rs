//! O corpo de um amigo: um personagem sem inteligência nenhuma, com o modelo de um policial ou de Leon, que mexemos quadro a quadro com os
//! movimentos do próprio jogo. Os policiais têm os mesmos ossos de Leon, na mesma ordem, do quadril aos dedos.

use mb_coop::{Look, Pose};
use mb_loader::memory::{Memory, ProcessMemory, module_base};

use super::call::{self, function};
use super::files::{File, Files};
use crate::game;
use crate::places::{body, bones, foe};

const METRE: f32 = 1000.0;
/// No personagem: o modelo dele, e o giro e o lugar da raiz.
const PIECES: u64 = 0x15C;
/// Numa peça: os sinais, o modelo e a próxima.
const PIECE_FLAGS: u64 = 4;
const PIECE_MODEL: u64 = 0xC;
/// O próprio jogo desmonta, no fim do quadro, quem tem este sinal.
const LEAVE: u32 = 0x400;
/// Um tipo que não é de ninguém: o jogo cria o personagem de base, que não pensa, não ataca e não é alvo.
const NOBODY: u32 = 0xFF;
/// Que luzes da sala valem para ele e até onde, como o jogo põe em cada inimigo. Sem isso ele fica preto.
const LIGHTS: u64 = 0x1B4;
const LIT: [u32; 2] = [0x0001_0002, u32::MAX];
const REACH: [(u64, f32); 3] = [(0x1C8, 1000.0), (0x1CC, 1000.0), (0x1D4, 2000.0)];

struct Piece {
    file: File,
    model: u32,
    paint: u32,
    /// O arquivo da pintura.
    paints: File,
    /// Os sinais que o jogo liga e desliga nesta peça.
    set: u32,
    clear: u32,
}

const fn piece(file: File, model: u32, paint: u32) -> Piece {
    Piece {
        file,
        model,
        paint,
        paints: file,
        set: 0,
        clear: 0,
    }
}

const fn face(model: u32, paint: u32) -> Piece {
    Piece {
        paints: File::Faces,
        ..piece(File::Police, model, paint)
    }
}

const PISTOL: Piece = piece(File::Handgun, 0x18, 0x14);

/// A aparência, com as peças na ordem do jogo: a primeira é a que tem os ossos.
struct Outfit {
    id: &'static str,
    name: &'static str,
    pieces: &'static [Piece],
}

const OUTFITS: [Outfit; 3] = [
    Outfit {
        id: "leon",
        name: "Leon",
        pieces: &[
            piece(File::Leon, 0x10, 0x14),
            piece(File::Leon, 0x28, 0x14),
            Piece {
                clear: 8,
                ..piece(File::Leon, 0x34, 0x14)
            },
            piece(File::Leon, 0x20, 0x1C),
            piece(File::Leon, 0x18, 0x1C),
            Piece {
                set: 0x40,
                ..piece(File::Leon, 0x24, 0x1C)
            },
            piece(File::Leon, 0x48, 0x44),
            piece(File::Leon, 0x50, 0x44),
            PISTOL,
        ],
    },
    Outfit {
        id: "policial-motorista",
        name: "Policial motorista",
        pieces: &[piece(File::Police, 0x1C, 0x18), face(0x20, 0x10), PISTOL],
    },
    Outfit {
        id: "policial-passageiro",
        name: "Policial do passageiro",
        pieces: &[piece(File::Police, 0x10, 0x18), face(0x14, 0x14), PISTOL],
    },
];

pub fn looks() -> Vec<Look> {
    OUTFITS.iter().map(|o| Look::new(o.id, o.name)).collect()
}

/// O que o corpo faz, com o lugar do movimento e dos tempos dele no arquivo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Doing {
    Standing,
    Walking,
    Backing,
    Running,
    Aiming,
    Shooting,
}

impl Doing {
    /// Os quadros, os tempos, e se repete.
    const fn motion(self) -> (File, u32, u32, bool) {
        match self {
            Self::Standing => (File::Handgun, 0x2C, 0x30, true),
            Self::Walking => (File::Handgun, 0x44, 0x48, true),
            Self::Backing => (File::Handgun, 0x54, 0x58, true),
            Self::Running => (File::Handgun, 0x4C, 0x50, true),
            Self::Aiming => (File::Handgun, 0x98, 0, false),
            Self::Shooting => (File::Handgun, 0xA4, 0, false),
        }
    }

    /// Pelo que a pose diz. `ahead` = quanto ele anda para onde olha, em m/s.
    fn of(pose: &Pose) -> Self {
        let [x, _, z] = pose.velocity;
        let speed = x.hypot(z);
        let yaw = pose.yaw.to_radians();
        let ahead = z * yaw.cos() - x * yaw.sin();
        if speed < 0.25 {
            return match pose.flags & super::AIMING {
                0 => Self::Standing,
                _ => Self::Aiming,
            };
        }
        match (ahead < -0.1, speed > 2.6) {
            (true, _) => Self::Backing,
            (_, true) => Self::Running,
            _ => Self::Walking,
        }
    }
}

pub struct Body {
    pub at: u64,
    doing: Option<Doing>,
    /// O golpe em andamento, até o movimento acabar.
    pub shot: bool,
}

/// O que há na corrente de peças de um personagem ainda é nosso? O jogo reaproveita o lugar de quem saiu.
fn ours(files: &Files, at: u64) -> bool {
    let m = &ProcessMemory;
    let plain = (module_base() + call::PLAIN) as u32;
    let flags = m.u32(at + foe::FLAGS).unwrap_or_default();
    let piece = m.u32(at + PIECES).unwrap_or_default();
    m.u32(at) == Some(plain)
        && flags & 0x601 == 1
        && piece >= 0x1_0000
        && (m.u32(u64::from(piece) + PIECE_MODEL)).is_some_and(|model| files.owns(model))
}

impl Body {
    /// Põe o corpo na sala. Só com os arquivos prontos, e no começo do quadro.
    pub fn new(files: &Files, look: &str, at: [f32; 3], yaw: f32) -> Result<Self, String> {
        let outfit = (OUTFITS.iter().find(|o| o.id == look)).unwrap_or(&OUTFITS[1]);
        let part = |p: &Piece| Some((files.part(p.file, p.model)?, files.part(p.paints, p.paint)?));
        let parts: Option<Vec<_>> = outfit.pieces.iter().map(part).collect();
        let parts = parts.ok_or("o modelo do amigo não está no arquivo do jogo")?;
        let base = module_base();
        // SAFETY: todas conferidas em `start`; é a thread do jogo, no começo do quadro, e os modelos ficam na memória para sempre.
        let who = unsafe { function::<call::New>(call::NEW)((base + call::CROWD) as u32, NOBODY) };
        if who == 0 {
            return Err("não cabe mais ninguém nesta sala".into());
        }
        let place = u64::from(who);
        game::write(place + body::POSITION, &at.map(|v| v * METRE));
        game::write(place + body::YAW, &[-yaw.to_radians()]);
        for (i, (model, paint)) in parts.into_iter().enumerate() {
            // SAFETY: idem.
            let piece = unsafe {
                if i == 0 {
                    function::<call::Dress>(call::DRESS)(who, model, paint)
                } else {
                    let new = function::<call::Piece>(call::PIECE);
                    let piece = new((base + call::PIECES) as u32, model, paint);
                    if piece != 0 {
                        function::<call::Wear>(call::WEAR)(who, piece);
                    }
                    piece
                }
            };
            if piece == 0 {
                leave(place);
                return Err("o jogo não tem lugar para mais um modelo".into());
            }
            let about = &outfit.pieces[i];
            let flags = u64::from(piece) + PIECE_FLAGS;
            let now = ProcessMemory.u32(flags).unwrap_or_default();
            game::number(flags, (now | about.set) & !about.clear);
        }
        game::number(place + LIGHTS, LIT[0]);
        game::number(place + LIGHTS + 4, LIT[1]);
        for (at, far) in REACH {
            game::write(place + at, &[far]);
        }
        Ok(Self {
            at: place,
            doing: None,
            shot: false,
        })
    }

    pub fn here(&self, files: &Files) -> bool {
        ours(files, self.at)
    }

    pub fn leave(&self, files: &Files) {
        if self.here(files) {
            leave(self.at);
        }
    }

    pub fn put(&self, at: [f32; 3], yaw: f32) {
        game::write(self.at + body::POSITION, &at.map(|v| v * METRE));
        game::write(self.at + body::YAW, &[-yaw.to_radians()]);
    }

    pub fn hide(&self) {
        let [_, y, _] = game::three(self.at + body::POSITION).unwrap_or_default();
        game::write(self.at + body::POSITION + 4, &[y - 500.0 * METRE]);
    }

    /// Um quadro: o lugar, o giro e o movimento.
    pub fn follow(&mut self, files: &Files, pose: &Pose) {
        self.put(pose.at, pose.yaw);
        let doing = match Doing::of(pose) {
            Doing::Aiming if self.shot => Doing::Shooting,
            other => other,
        };
        self.play(files, doing);
    }

    fn play(&mut self, files: &Files, doing: Doing) {
        let who = self.at as u32;
        if self.doing != Some(doing) {
            let (file, frames, times, again) = doing.motion();
            let Some(frames) = files.part(file, frames) else {
                return;
            };
            let times = files.part(file, times).filter(|_| times != 0).unwrap_or(0);
            // Repete, ou para no último quadro.
            let mode = if again { 5 } else { 1 };
            let blend = if self.doing.is_some() { 8 } else { 0 };
            let mine = who + bones::BODY as u32;
            // SAFETY: conferida em `start`; o personagem é nosso (`here`) e os quadros ficam na memória para sempre.
            unsafe {
                let start = function::<call::Motion>(call::MOTION);
                start(who, mine, frames, times, blend, mode, 0.0, 0);
            }
            self.doing = Some(doing);
        }
        // SAFETY: idem.
        let ended = unsafe {
            let ended = function::<call::Move>(call::MOVE)(who, 0);
            // O movimento só leva os ossos que ele mexe: os dedos ficariam no lugar de antes.
            function::<call::Join>(call::JOIN)(who);
            ended
        };
        if ended != 0 && doing == Doing::Shooting {
            self.shot = false;
        }
    }
}

fn leave(at: u64) {
    let flags = ProcessMemory.u32(at + foe::FLAGS).unwrap_or_default();
    game::number(at + foe::FLAGS, flags | LEAVE);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose(yaw: f32, velocity: [f32; 3], flags: u32) -> Pose {
        Pose {
            yaw,
            velocity,
            flags,
            ..Pose::default()
        }
    }

    #[test]
    fn the_first_look_is_the_hero_and_the_others_are_not() {
        let looks = looks();
        assert_eq!(looks[0].id, "leon");
        assert_eq!(
            mb_coop::choose(&looks, "").unwrap().id,
            "policial-motorista"
        );
    }

    #[test]
    fn what_the_body_does_comes_from_how_the_friend_moves() {
        // Giro 0 olha para +Z; o jogo e o contrato contam para lados opostos.
        assert_eq!(Doing::of(&pose(0.0, [0.0; 3], 0)), Doing::Standing);
        assert_eq!(
            Doing::of(&pose(0.0, [0.0; 3], super::super::AIMING)),
            Doing::Aiming
        );
        assert_eq!(Doing::of(&pose(0.0, [0.0, 0.0, 1.5], 0)), Doing::Walking);
        assert_eq!(Doing::of(&pose(0.0, [0.0, 0.0, -1.5], 0)), Doing::Backing);
        assert_eq!(Doing::of(&pose(-90.0, [4.0, 0.0, 0.0], 0)), Doing::Running);
        assert_eq!(Doing::of(&pose(90.0, [1.5, 0.0, 0.0], 0)), Doing::Backing);
    }
}

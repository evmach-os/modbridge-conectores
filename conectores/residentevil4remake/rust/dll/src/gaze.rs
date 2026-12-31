//! Para onde a câmera do jogo olha, enquanto ela é a do personagem. O jogo oferece portas e itens, anda e mira a partir dela: em VR ela
//! acompanha a cabeça, ou a arma erguida. A imagem não depende disso: o mundo só gira em volta da pessoa quando ela, ou o jogo, gira.

use std::f32::consts::{PI, TAU};

use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_vr::math::{Quat, Vec3};

use crate::pad;
use crate::player::Player;

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Number = extern "system-unwind" fn(Object, Object) -> f32;
type Turn = extern "system-unwind" fn(Object, Object, f32, f32);

const TWIRL: &str = "chainsaw.TwirlerCameraControllerRoot";
/// Mais que isto, o jogo não olha para cima nem para baixo.
const STEEP: f32 = 1.2;
/// Mais que isto num quadro não é um giro.
const JUMP: f32 = 0.35;

pub struct Gaze {
    busy: Get,
    yaw: Number,
    turn: Turn,
}

/// O que se sabe de um quadro para o outro.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Facing {
    /// A frente do espaço da pessoa, no mundo do jogo, e a última volta posta na câmera dele.
    known: Option<(f32, f32)>,
}

impl Facing {
    pub const fn new() -> Self {
        Self { known: None }
    }

    pub fn is_known(&self) -> bool {
        self.known.is_some()
    }

    pub fn forget(&mut self) {
        self.known = None;
    }

    /// A frente da pessoa agora. `game` = para onde a câmera do jogo olha: com o analógico empurrado (`stick`), o que ela andou desde
    /// a última vez é a pessoa girando. O que o jogo gira sozinho, ao erguer a arma ou ajudar a mira, não gira ninguém. `head` = quanto
    /// a cabeça está virada, quando a pessoa volta ao mundo olhando de lado.
    fn front(&self, game: f32, head: f32, stick: bool) -> f32 {
        match self.known {
            Some((front, put)) => {
                let turned = wrap(game - put);
                let ours = stick && turned.abs() < JUMP;
                wrap(front + if ours { turned } else { 0.0 })
            }
            None => wrap(game - head),
        }
    }
}

fn wrap(angle: f32) -> f32 {
    (angle + PI).rem_euclid(TAU) - PI
}

impl Gaze {
    pub fn find(types: &Db) -> Result<Self, String> {
        let at = |of, name| types.address(of, name, &[]).map(|a| a as usize);
        let all = [
            at("chainsaw.MainCameraController", "get_BusyCameraController")?,
            at(TWIRL, "get_Yaw")?,
            at(TWIRL, "setYawPitch")?,
        ];
        // SAFETY: o banco diz que ali estão estas funções; as assinaturas são as do motor para elas.
        unsafe {
            Ok(Self {
                busy: std::mem::transmute::<usize, Get>(all[0]),
                yaw: std::mem::transmute::<usize, Number>(all[1]),
                turn: std::mem::transmute::<usize, Turn>(all[2]),
            })
        }
    }

    /// A frente da pessoa. Só com a câmera do personagem no comando ([`crate::player::Players::has_camera`]).
    pub fn front(&self, player: &Player, facing: &Facing, head: f32) -> Option<Quat> {
        let camera = self.camera(player)?;
        // A câmera do jogo conta a volta a partir de +Z; a frente aqui é −Z.
        let game = (self.yaw)(player.context, camera) + PI;
        Some(Quat::from_yaw(facing.front(game, head, pad::turning())))
    }

    /// Põe a câmera do jogo olhando para onde `look` olha.
    pub fn look(&self, player: &Player, facing: &mut Facing, front: Quat, look: Quat) {
        let Some(camera) = self.camera(player) else {
            return;
        };
        let way = look.rotate(Vec3::FORWARD);
        let up = way.y.clamp(-1.0, 1.0).asin().clamp(-STEEP, STEEP);
        (self.turn)(player.context, camera, wrap(look.heading() - PI), up);
        // O jogo pode não aceitar tudo: vale o que ficou.
        let put = (self.yaw)(player.context, camera) + PI;
        facing.known = Some((front.heading(), put));
    }

    fn camera(&self, player: &Player) -> Option<Object> {
        let camera = (self.busy)(player.context, player.chooser);
        (!camera.is_null()).then_some(camera)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_world_turns_only_when_the_game_does() {
        let mut facing = Facing::new();
        let near = |a: f32, b: f32| assert!(wrap(a - b).abs() < 1e-4, "{a} {b}");
        // Entrou no mundo com a cabeça virada 0,5: o que o jogo mostrava fica diante dela.
        near(facing.front(1.0, 0.5, false), 0.5);
        // A cabeça foi para 0,9 e a câmera do jogo com ela: a frente é a mesma.
        facing.known = Some((0.5, 1.4));
        near(facing.front(1.4, 0.9, true), 0.5);
        // O analógico girou 0,2, mesmo passando da volta inteira.
        near(facing.front(1.6 - TAU, 0.9, true), 0.7);
        // O jogo sozinho não gira ninguém, nem de uma vez.
        near(facing.front(1.5, 0.9, false), 0.5);
        near(facing.front(0.0, 0.9, true), 0.5);
    }
}

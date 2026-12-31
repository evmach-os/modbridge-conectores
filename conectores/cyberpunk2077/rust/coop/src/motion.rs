//! Contas do corpo: do headset para a pose da sala, e da pose do amigo para o próximo passo do corpo dele.
//!
//! No Cyberpunk, Z é a altura e o `yaw` do contrato é 0 = +Y, 90 = +X. O espaço do corpo (CONTRACTS §26.7) é X para a direita,
//! Y para cima e -Z para a frente.

use mb_coop::{Body, Hand, Limb, Pose};
use mb_shim::v1::{VrFrame, VrPose};

/// O V anda a uns 2 m/s, corre a 5 e dispara a 8.
const RUN: f32 = 3.0;
const SPRINT: f32 = 6.5;
pub type At = [f64; 3];

fn length(v: &[f32]) -> f32 {
    v.iter().map(|v| v * v).sum::<f32>().sqrt()
}

/// Diferença entre dois ângulos, em graus, de -180 a 180.
pub fn turn(from: f32, to: f32) -> f32 {
    (to - from + 180.0).rem_euclid(360.0) - 180.0
}

// ---- cabeça e mãos

type Quat = [f32; 4];

fn multiply([ax, ay, az, aw]: Quat, [bx, by, bz, bw]: Quat) -> Quat {
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

fn rotate(q: Quat, [x, y, z]: [f32; 3]) -> [f32; 3] {
    let back = [-q[0], -q[1], -q[2], q[3]];
    let [x, y, z, _] = multiply(multiply(q, [x, y, z, 0.0]), back);
    [x, y, z]
}

/// O corpo a partir do headset, com a cabeça a `eyes` metros do chão. No VR deste jogo o `yaw` da pose já é o da câmera, com a
/// cabeça junto: por isso o giro dela para os lados sai daqui.
pub fn body(frame: &VrFrame, eyes: f32) -> Option<Body> {
    if !frame.status.as_ref()?.active {
        return None;
    }
    let read = |p: &VrPose| {
        let (at, q) = (p.position.as_ref()?, p.rotation.as_ref()?);
        let limb = Limb {
            at: [at.x as f32, at.y as f32, at.z as f32],
            turn: [q.x, q.y, q.z, q.w],
        };
        p.tracked.then_some(limb)
    };
    let head = read(frame.head.as_ref()?)?;
    let [x, _, z] = rotate(head.turn, [0.0, 0.0, -1.0]);
    let half = x.atan2(-z) / 2.0;
    // Girar em volta de Y por `side` deixa a frente da cabeça em -Z.
    let side = [0.0, half.sin(), 0.0, half.cos()];
    let limb = |l: Limb| {
        let from = std::array::from_fn(|i| l.at[i] - head.at[i]);
        let [x, y, z] = rotate(side, from);
        Limb {
            at: [x, y + eyes, z],
            turn: multiply(side, l.turn),
        }
    };
    let hand = |h: &Option<mb_shim::v1::VrHandState>| {
        let h = h.as_ref()?;
        let input = h.input.unwrap_or_default();
        Some(Hand {
            limb: limb(read(h.pose.as_ref()?)?),
            fingers: [0.0, input.trigger, input.grip, input.grip, input.grip],
        })
    };
    Some(Body {
        head: limb(head),
        left: hand(&frame.left),
        right: hand(&frame.right),
    })
}

/// Um ponto do espaço do corpo no mapa do jogo.
pub fn in_world(pose: &Pose, [x, y, z]: [f32; 3]) -> At {
    let (sin, cos) = f64::from(pose.yaw).to_radians().sin_cos();
    let (right, up, ahead) = (f64::from(x), f64::from(y), f64::from(-z));
    let [px, py, pz] = pose.at.map(f64::from);
    [
        px + right * cos + ahead * sin,
        py - right * sin + ahead * cos,
        pz + up,
    ]
}

/// Para onde a cabeça olha, 5 m à frente.
pub fn gaze(pose: &Pose, head: &Limb) -> At {
    let ahead = rotate(head.turn, [0.0, 0.0, -5.0]);
    in_world(pose, std::array::from_fn(|i| head.at[i] + ahead[i]))
}

// ---- o boneco

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    Stay,
    /// Anda até o ponto; o passo é o `moveMovementType` do jogo.
    Walk {
        to: At,
        gait: &'static str,
    },
    Teleport {
        to: At,
        yaw: f32,
    },
}

/// Fora disto, andar não alcança mais.
const LOST_M: f64 = 6.0;
const FLOOR_M: f64 = 2.5;
const NEAR_M: f64 = 0.35;
const AGAIN_MS: i64 = 1_000;
const TURN_MS: i64 = 300;
const TURN_DEG: f32 = 20.0;

/// O que um boneco faz agora.
#[derive(Debug, Clone, PartialEq)]
pub struct Move {
    pub entity: u64,
    pub step: Step,
    /// Para onde olha e onde estão os punhos, no mapa; só de quem está em VR.
    pub reach: Option<Reach>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reach {
    pub gaze: Option<At>,
    pub left: Option<At>,
    pub right: Option<At>,
}

impl Reach {
    /// Sem VR vai vazio, para soltar o que estiver preso.
    pub fn of(pose: &Pose) -> Reach {
        let hand = |h: Option<Hand>| Some(in_world(pose, h?.limb.at));
        Reach {
            gaze: pose.body.map(|b| gaze(pose, &b.head)),
            left: pose.body.and_then(|b| hand(b.left)),
            right: pose.body.and_then(|b| hand(b.right)),
        }
    }
}

/// A última ordem dada a um boneco: repetir a mesma a cada quadro faria ele tropeçar.
#[derive(Debug, Clone, Copy, Default)]
pub struct Orders {
    to: At,
    gait: &'static str,
    at_ms: Option<i64>,
}

impl Orders {
    /// O que fazer agora com o corpo de um amigo que está em `here`, virado para `yaw`, e devia estar em `goal`.
    pub fn next(&mut self, here: At, yaw: f32, goal: &Pose, now_ms: i64) -> Step {
        let to = goal.at.map(f64::from);
        let far = (to[0] - here[0]).hypot(to[1] - here[1]);
        let since = self.at_ms.map_or(i64::MAX, |t| now_ms - t);
        if far > LOST_M || (to[2] - here[2]).abs() > FLOOR_M {
            // A leitura ainda não viu o teleporte anterior.
            if self.gait.is_empty() && since < TURN_MS {
                return Step::Stay;
            }
            return self.teleport(to, goal.yaw, now_ms);
        }
        let moving = length(&goal.velocity[..2]);
        if far > NEAR_M {
            // Mira um pouco à frente, para não parar a cada pose.
            let to = std::array::from_fn(|i| to[i] + 0.4 * f64::from(goal.velocity[i]));
            let gait = match moving + 1.5 * (far as f32 - 1.0).max(0.0) {
                s if s >= SPRINT => "Sprint",
                s if s >= RUN => "Run",
                _ => "Walk",
            };
            let same = self.gait == gait && mb_cyberpunk_rtti::space::distance(self.to, to) < 0.4;
            if same && since < AGAIN_MS || since < 100 {
                return Step::Stay;
            }
            *self = Orders {
                to,
                gait,
                at_ms: Some(now_ms),
            };
            return Step::Walk { to, gait };
        }
        if moving < 0.3 && turn(yaw, goal.yaw).abs() > TURN_DEG && since >= TURN_MS {
            return self.teleport(here, goal.yaw, now_ms);
        }
        Step::Stay
    }

    fn teleport(&mut self, to: At, yaw: f32, now_ms: i64) -> Step {
        *self = Orders {
            to,
            gait: "",
            at_ms: Some(now_ms),
        };
        Step::Teleport { to, yaw }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_shim::v1::{Vec3, VrHandState, VrInput, VrRotation, VrStatus};

    fn close(a: &[f64], b: &[f64]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)
    }

    #[test]
    fn o_giro_e_o_mais_curto() {
        assert!((turn(350.0, 10.0) - 20.0).abs() < 1e-3 && (turn(10.0, 350.0) + 20.0).abs() < 1e-3);
    }

    #[test]
    fn espaco_do_corpo_no_mapa() {
        let at = [10.0, 20.0, 5.0];
        let p = |yaw| Pose {
            at,
            yaw,
            ..Pose::default()
        };
        // Virado para +Y: a direita é +X. Virado para +X: a direita é -Y.
        assert!(close(
            &in_world(&p(0.0), [1.0, 1.7, -2.0]),
            &[11.0, 22.0, 6.7]
        ));
        assert!(close(
            &in_world(&p(90.0), [1.0, 1.7, -2.0]),
            &[12.0, 19.0, 6.7]
        ));
        let ahead = Limb {
            at: [0.0, 1.7, 0.0],
            turn: [0.0, 0.0, 0.0, 1.0],
        };
        assert!(close(&gaze(&p(90.0), &ahead), &[15.0, 20.0, 6.7]));
    }

    fn frame(degrees: f32) -> VrFrame {
        // Yaw do OpenXR: positivo = para a esquerda.
        let half = degrees.to_radians() / 2.0;
        let turn = VrRotation {
            x: 0.0,
            y: half.sin(),
            z: 0.0,
            w: half.cos(),
        };
        let pose = |x: f64, y: f64, z: f64| VrPose {
            tracked: true,
            position: Some(Vec3 { x, y, z }),
            rotation: Some(turn),
            ..VrPose::default()
        };
        // Meio metro à frente da cabeça, para onde ela olha.
        let r = f64::from(degrees).to_radians();
        VrFrame {
            status: Some(VrStatus {
                active: true,
                ..VrStatus::default()
            }),
            head: Some(pose(1.0, 0.1, 2.0)),
            right: Some(VrHandState {
                pose: Some(pose(1.0 - 0.5 * r.sin(), -0.3, 2.0 - 0.5 * r.cos())),
                input: Some(VrInput {
                    trigger: 1.0,
                    ..VrInput::default()
                }),
                ..VrHandState::default()
            }),
            ..VrFrame::default()
        }
    }

    #[test]
    fn a_mao_a_frente_do_rosto_fica_a_frente_do_corpo() {
        for degrees in [0.0, 90.0, -140.0] {
            let b = body(&frame(degrees), 1.7).unwrap();
            let hand = b.right.unwrap();
            let got = hand.limb.at.map(f64::from);
            assert!(close(&got, &[0.0, 1.3, -0.5]), "{degrees}: {got:?}");
            assert!(hand.limb.turn[1].abs() < 1e-4, "o giro da cabeça saiu");
            assert_eq!((hand.fingers[1], b.left), (1.0, None));
            assert!(b.pack().is_some());
        }
        let mut off = frame(0.0);
        off.status.as_mut().unwrap().active = false;
        assert!(body(&off, 1.7).is_none());
    }

    #[test]
    fn o_amigo_anda_perto_e_teleporta_longe() {
        let mut o = Orders::default();
        let goal = |x: f32, v: f32| Pose {
            at: [x, 0.0, 0.0],
            yaw: 90.0,
            velocity: [v, 0.0, 0.0],
            ..Pose::default()
        };
        let gait = |s: Step| match s {
            Step::Walk { gait, .. } => gait,
            _ => "",
        };
        assert_eq!(gait(o.next([0.0; 3], 90.0, &goal(1.0, 2.0), 0)), "Walk");
        // A mesma ordem não se repete.
        assert_eq!(
            o.next([0.1, 0.0, 0.0], 90.0, &goal(1.1, 2.0), 200),
            Step::Stay
        );
        assert_eq!(gait(o.next([0.0; 3], 90.0, &goal(3.0, 7.0), 400)), "Sprint");
        let far = o.next([0.0; 3], 90.0, &goal(30.0, 0.0), 600);
        assert_eq!(
            far,
            Step::Teleport {
                to: [30.0, 0.0, 0.0],
                yaw: 90.0
            }
        );
        assert_eq!(o.next([0.0; 3], 90.0, &goal(30.0, 0.0), 700), Step::Stay);
        // Parado no lugar certo, só vira.
        let turned = o.next([30.0, 0.0, 0.0], 0.0, &goal(30.0, 0.0), 1_500);
        assert_eq!(
            turned,
            Step::Teleport {
                to: [30.0, 0.0, 0.0],
                yaw: 90.0
            }
        );
        assert_eq!(
            o.next([30.0, 0.0, 0.0], 85.0, &goal(30.0, 0.0), 2_500),
            Step::Stay
        );
    }
}

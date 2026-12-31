//! O mecanismo de cada arma do jogo, e as juntas do modelo dela que a mão da pessoa mexe. Quem faz as contas da recarga é o
//! [`mb_vr_hands::reload`].

use std::sync::{Mutex, OnceLock, PoisonError};

use mb_loader::filelog::FileLog;
use mb_vr::math::{Pose, Quat, Vec3};
use mb_vr_hands::reload::{Action, Feed, Kind, Mechanism, Points, Shown, When};

/// Uma peça do modelo: a junta dela, e o ponto que a mão pega a partir da junta (m; X esquerda, Y cima,
/// Z frente da arma).
#[derive(Debug, Clone, Copy)]
pub struct Piece {
    pub joint: &'static str,
    pub at: [f32; 3],
    /// Quanto ela anda, ou gira (rad, em volta de cada eixo).
    pub way: [f32; 3],
    pub turn: [f32; 3],
}

/// Uma arma (`chainsaw.WeaponID`).
#[derive(Debug, Clone, Copy)]
pub struct Arm {
    pub id: i32,
    pub kind: Kind,
    /// `None` = o do tipo.
    pub how: Option<Mechanism>,
    /// Quantas balas entram de cada vez, fora do carregador. 0 = todas as que cabem.
    pub each: u32,
    /// Por onde as balas entram.
    pub load: Option<Piece>,
    /// Ferrolho, telha ou tambor.
    pub action: Option<Piece>,
}

static LOG: OnceLock<FileLog> = OnceLock::new();

pub fn log(to: &FileLog) {
    _ = LOG.set(to.clone());
}

/// Uma parte que ficou de fora, no registro.
pub fn tell(text: &str) {
    if let Some(log) = LOG.get() {
        log.line(text);
    }
}

/// As peças da arma na mão, no último quadro.
static SEEN: Mutex<Option<(i32, Points)>> = Mutex::new(None);
/// As armas que ficam com o gesto simples, já ditas no registro.
static SIMPLE: Mutex<Vec<i32>> = Mutex::new(Vec::new());

fn simple(id: i32, why: &str) {
    let mut all = SIMPLE.lock().unwrap_or_else(PoisonError::into_inner);
    if !all.contains(&id) {
        all.push(id);
        tell(&format!("arma {id} com a recarga simples: {why}"));
    }
}

/// A arma, se as mãos a recarregam por partes. `counted` = o jogo diz quantas balas cabem.
pub fn usable(id: i32, counted: bool) -> Option<&'static Arm> {
    let Some(arm) = of(id) else {
        simple(id, "não conheço o mecanismo dela");
        return None;
    };
    if !counted && arm.mechanism().feed != Feed::Magazine {
        simple(id, "o jogo não diz quantas balas cabem");
        return None;
    }
    let lost = SIMPLE.lock().unwrap_or_else(PoisonError::into_inner);
    (!lost.contains(&id)).then_some(arm)
}

/// Mede as peças da arma na mão.
pub fn see(arm: &Arm, rest: impl Fn(&str) -> Option<Vec3>, seen: Pose) {
    let points = arm.points(rest, seen);
    if points.is_none() {
        simple(arm.id, "não achei as peças dela no modelo");
    }
    let points = points.map(|p| (arm.id, p));
    let mut last = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    #[cfg(debug_assertions)]
    {
        static SAID: Mutex<Option<(i32, Points)>> = Mutex::new(None);
        let mut said = SAID.lock().unwrap_or_else(PoisonError::into_inner);
        let same = said.zip(points).is_some_and(|(a, b)| {
            let far = a.1.load.distance(b.1.load) + a.1.action.distance(b.1.action);
            a.0 == b.0 && far < 0.01
        });
        if !same {
            *said = points;
            crate::carry::note(format!("pontos: {points:?}"));
        }
    }
    *last = points;
}

pub fn points(id: i32) -> Option<Points> {
    let seen = *SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    seen.filter(|(of, _)| *of == id).map(|(_, points)| points)
}

/// Quanto a mão que firma a arma anda com a telha.
pub fn pulled(arm: &Arm, shown: Shown) -> Vec3 {
    let way = points(arm.id).filter(|_| arm.mechanism().action == Action::Pump);
    way.map_or(Vec3::ZERO, |p| p.way * shown.action)
}

pub fn of(id: i32) -> Option<&'static Arm> {
    ARMS.iter().find(|a| a.id == id)
}

impl Arm {
    pub fn mechanism(&self) -> Mechanism {
        self.how.unwrap_or_else(|| self.kind.mechanism())
    }

    /// As peças vistas da mão da pessoa. `rest` = o lugar de uma junta no modelo parado; `seen` = a arma, da mão, nos eixos da mira.
    /// O que a tabela não diz fica no padrão do tipo. `None` = o modelo não tem uma das juntas.
    pub fn points(&self, rest: impl Fn(&str) -> Option<Vec3>, seen: Pose) -> Option<Points> {
        let usual = Points::of(self.kind);
        let find = |piece: Piece| {
            let [x, y, z] = piece.at;
            let at = rest(piece.joint)? + Vec3::new(x, y, z);
            let [x, y, z] = piece.way;
            let way = seen.rotation.rotate(Vec3::new(x, y, z));
            Some((seen.transform_point(at), way))
        };
        let find = |piece: Option<Piece>| match piece {
            Some(piece) => find(piece).map(Some),
            None => Some(None),
        };
        let (load, action) = (find(self.load)?, find(self.action)?);
        let far = |way: &Vec3| way.length() > 0.01;
        Some(Points {
            load: load.map_or(usual.load, |l| l.0),
            eject: load.map(|l| l.1).filter(far).unwrap_or(usual.eject),
            action: action.map_or(usual.action, |a| a.0),
            way: action.map(|a| a.1).filter(far).unwrap_or(usual.way),
            ..usual
        })
    }
}

impl Piece {
    /// Onde a junta fica com a peça a esta parte do caminho, a partir de onde ela fica no repouso.
    pub fn moved(&self, rest: Pose, part: f32) -> Pose {
        let [x, y, z] = self.way.map(|v| v * part);
        let [a, b, c] = self.turn.map(|v| v * part);
        let axis = |v, angle| Quat::from_axis_angle(v, angle);
        let turn = axis(Vec3::new(1.0, 0.0, 0.0), a)
            * axis(Vec3::new(0.0, 1.0, 0.0), b)
            * axis(Vec3::new(0.0, 0.0, 1.0), c);
        Pose::new(rest.position + Vec3::new(x, y, z), turn * rest.rotation)
    }
}

/// Uma peça que anda reto, a partir de uma junta presa na raiz.
const fn slides(joint: &'static str, at: [f32; 3], way: [f32; 3]) -> Option<Piece> {
    Some(Piece {
        joint,
        at,
        way,
        turn: [0.0; 3],
    })
}

/// O carregador no punho: a mão o pega pela base, e ele sai para baixo.
const GRIP: Option<Piece> = slides("_04", [0.0, -0.10, -0.02], [0.0, -0.07, 0.0]);

/// O ferrolho de uma pistola, pego por trás.
const fn pistol(id: i32) -> Arm {
    Arm {
        id,
        kind: Kind::Pistol,
        how: None,
        each: 1,
        load: GRIP,
        action: slides("_01", [0.0, 0.0, -0.10], [0.0, 0.0, -0.045]),
    }
}

/// De carregador fixo: com o ferrolho atrás, um pente entra por cima e a enche.
const fn clip(id: i32) -> Arm {
    Arm {
        id,
        kind: Kind::Bolt,
        how: Some(Mechanism {
            feed: Feed::Top,
            action: Action::Slide,
            when: When::Empty,
        }),
        each: 0,
        load: slides("_04", [0.0; 3], [0.0; 3]),
        action: slides("_01", [0.0; 3], [0.0, 0.0, -0.05]),
    }
}

/// Uma arma de carregador, com a peça que a mão puxa para armar.
const fn magazine(id: i32, kind: Kind, load: Option<Piece>, action: Option<Piece>) -> Arm {
    Arm {
        id,
        kind,
        how: None,
        each: 1,
        load,
        action,
    }
}

/// O carregador na frente do punho.
const FRONT: Option<Piece> = slides("_04", [0.0, -0.08, 0.0], [0.0, -0.07, 0.0]);

/// O mecanismo de cada uma é o que as juntas do modelo fazem quando o jogo atira e recarrega. De fora: 4900 a 4902, de um tiro só e sem
/// munição para pôr, e 6000 e 6001, que a campanha não dá.
const ARMS: &[Arm] = &[
    pistol(4000),
    pistol(4001),
    clip(4002),
    pistol(4003),
    pistol(4004),
    clip(4005),
    // De telha: os cartuchos entram por baixo, pela janela do tubo.
    Arm {
        id: 4100,
        kind: Kind::Pump,
        how: None,
        each: 1,
        load: slides("_08", [0.0, -0.01, 0.0], [0.0; 3]),
        action: slides("_01", [0.0; 3], [0.0, 0.0, -0.083]),
    },
    // Semiautomática: o ferrolho do lado anda sozinho a cada tiro.
    Arm {
        id: 4101,
        kind: Kind::Shells,
        how: None,
        each: 1,
        load: slides("_06", [0.0, -0.01, 0.0], [0.0; 3]),
        action: slides("_08", [-0.03, 0.0, 0.0], [0.0, 0.0, -0.095]),
    },
    // Tambor fixo de doze câmaras, com a janela do lado, dois cartuchos por vez. Não há peça para armar.
    Arm {
        id: 4102,
        kind: Kind::Shells,
        how: Some(Mechanism {
            feed: Feed::Loose,
            action: Action::None,
            when: When::Never,
        }),
        each: 2,
        load: slides("_17", [0.0; 3], [0.0; 3]),
        action: None,
    },
    // As que atiram sem parar: cada uma tem a alavanca num lugar, e só a primeira tem o carregador no punho.
    magazine(
        4200,
        Kind::Pistol,
        GRIP,
        slides("_09", [0.0; 3], [0.0, 0.0, -0.06]),
    ),
    magazine(
        4201,
        Kind::LongGun,
        FRONT,
        slides("_01", [0.0; 3], [0.0, 0.0, -0.10]),
    ),
    magazine(
        4202,
        Kind::LongGun,
        FRONT,
        slides("_02", [0.0; 3], [0.0, 0.0, -0.08]),
    ),
    // De ferrolho: as balas entram por cima, uma a uma.
    Arm {
        id: 4400,
        kind: Kind::Bolt,
        how: None,
        each: 1,
        load: slides("_10", [0.0, 0.05, 0.0], [0.0; 3]),
        action: slides("_01", [-0.05, 0.0, -0.08], [0.0, 0.0, -0.101]),
    },
    // Revólver que quebra: o cano desce, com o tambor, na dobradiça da frente.
    Arm {
        id: 4500,
        kind: Kind::Break,
        how: None,
        each: 1,
        load: slides("_05", [0.0, 0.0, -0.04], [0.0; 3]),
        action: Some(Piece {
            joint: "_04",
            at: [0.0, 0.03, 0.12],
            way: [0.0; 3],
            turn: [2.1, 0.0, 0.0],
        }),
    },
    // Rifle semiautomático: o carregador fica na frente do punho, e a mão puxa a alavanca do ferrolho.
    magazine(
        4401,
        Kind::LongGun,
        FRONT,
        slides("_01", [0.0, 0.0, 0.11], [0.0, 0.0, -0.10]),
    ),
    // O automático: a mão puxa a alavanca de trás.
    magazine(
        4402,
        Kind::LongGun,
        FRONT,
        slides("_02", [0.0, 0.0, -0.02], [0.0, 0.0, -0.09]),
    ),
    pistol(4501),
    // Revólver de tambor que sai para a esquerda.
    Arm {
        id: 4502,
        kind: Kind::Revolver,
        how: None,
        each: 1,
        load: slides("_04", [0.04, 0.0, -0.05], [0.0; 3]),
        action: Some(Piece {
            joint: "_04",
            at: [0.0, 0.03, -0.03],
            way: [0.0; 3],
            turn: [0.0, 0.0, -1.75],
        }),
    },
    // Lança virotes: o jogo puxa a corda sozinho, e a mão só põe o próximo.
    Arm {
        id: 4600,
        kind: Kind::Single,
        how: None,
        each: 1,
        load: slides("_06", [0.0; 3], [0.0; 3]),
        action: None,
    },
];

/// Só para os testes: com `juntas.txt`, que juntas da arma se mexem, e para onde.
#[cfg(debug_assertions)]
pub mod watch {
    use std::sync::{Mutex, PoisonError};
    use std::time::Instant;

    use mb_re_types::db::Db;
    use mb_re_types::engine::Object;
    use mb_re_types::joints::{Joints, Place};
    use mb_re_types::name::number;
    use mb_vr::math::{Pose, Quat, Vec3};

    type Get = extern "system-unwind" fn(Object, Object) -> Object;

    pub struct Watch {
        joints: Joints,
        owner: Get,
        transform: Get,
        last: Mutex<(i32, Option<Instant>, Vec<Place>)>,
    }

    fn pose(p: Place) -> Pose {
        let ([x, y, z], [a, b, c, d]) = (p.position, p.rotation);
        Pose::new(Vec3::new(x, y, z), Quat::new(a, b, c, d).normalized())
    }

    impl Watch {
        pub fn find(types: &Db) -> Result<Self, String> {
            let owner = types.address("via.Component", "get_GameObject", &[])? as usize;
            let transform = types.address("via.GameObject", "get_Transform", &[])? as usize;
            Ok(Self {
                joints: Joints::find(types)?,
                // SAFETY: o banco diz que ali estão estas funções, com esta assinatura.
                owner: unsafe { std::mem::transmute::<usize, Get>(owner) },
                // SAFETY: idem.
                transform: unsafe { std::mem::transmute::<usize, Get>(transform) },
                last: Mutex::new((0, None, Vec::new())),
            })
        }

        pub fn step(&self, context: Object, gun: Object, id: i32) {
            if !crate::carry::asked("juntas.txt") {
                return;
            }
            let body = (self.transform)(context, (self.owner)(context, gun));
            let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
            if last.0 != id {
                *last = (id, Some(Instant::now()), Vec::new());
                let whole = pose(self.joints.whole(context, body)).inverse();
                let names = (0..32).map(|i| format!("_{i:02}"));
                let more = ["_100", "_101", "vfx_muzzle1", "vfx_muzzle2"].map(String::from);
                let all = names.chain(more).filter_map(|name| {
                    let joint = self.joints.of(context, body, &[number(&name)])?[0];
                    let at = whole * pose(self.joints.world(context, joint));
                    let mm =
                        [at.position.x, at.position.y, at.position.z].map(|v| (v * 1000.0).round());
                    Some(format!("{name} {mm:?}"))
                });
                crate::carry::note(format!(
                    "juntas de {id}: {}",
                    all.collect::<Vec<_>>().join("; ")
                ));
            }
            let since = last.1.map_or(0, |t| t.elapsed().as_millis());
            for i in 0..32_usize {
                let name = format!("_{i:02}");
                let joint = self.joints.of(context, body, &[number(&name)]);
                let (now, rest) = joint.map_or_else(Default::default, |j| {
                    let now = self.joints.local(context, j[0]);
                    (now, self.joints.rest(context, j[0]))
                });
                if last.2.len() <= i {
                    last.2.push(rest);
                }
                let was = last.2[i];
                let far = |a: &[f32], b: &[f32]| {
                    let all = a.iter().zip(b).map(|(a, b)| (a - b).abs());
                    all.fold(0.0, f32::max)
                };
                let moved = far(&now.position, &was.position) > 0.004;
                if moved || far(&now.rotation, &was.rotation) > 0.05 {
                    last.2[i] = now;
                    let by: Vec<_> = (now.position.iter().zip(rest.position))
                        .map(|(a, b)| ((a - b) * 1000.0).round())
                        .collect();
                    let turn = now.rotation.map(|q| (q * 100.0).round() / 100.0);
                    crate::carry::note(format!(
                        "junta {id} {since} {name} mm {by:?} giro {turn:?}"
                    ));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, PI};

    use super::*;

    const PIECE: Piece = Piece {
        joint: "_01",
        at: [0.0, 0.01, 0.0],
        way: [0.0, 0.0, -0.06],
        turn: [0.0; 3],
    };

    fn arm(action: Option<Piece>) -> Arm {
        Arm {
            id: 1,
            kind: Kind::Pump,
            how: None,
            each: 1,
            load: None,
            action,
        }
    }

    #[test]
    fn the_pieces_are_seen_from_the_hand() {
        // A frente do modelo é +Z, a da mira é −Z: o que está na frente fica com o "trás" negativo, e puxar vai para trás.
        let seen = Pose::new(Vec3::new(0.0, 0.02, 0.0), Quat::from_yaw(PI));
        let rest = |name: &str| (name == PIECE.joint).then_some(Vec3::new(0.03, 0.05, 0.3));
        let points = arm(Some(PIECE)).points(rest, seen).unwrap();
        assert!(points.action.distance(Vec3::new(-0.03, 0.08, -0.3)) < 1e-5);
        assert!(points.way.distance(Vec3::new(0.0, 0.0, 0.06)) < 1e-5);
        assert_eq!(points.load, Points::of(Kind::Pump).load);
    }

    #[test]
    fn a_missing_joint_is_said_and_an_unknown_piece_is_not() {
        let none = |_: &str| None;
        assert_eq!(arm(Some(PIECE)).points(none, Pose::IDENTITY), None);
        let usual = arm(None).points(none, Pose::IDENTITY);
        assert_eq!(usual, Some(Points::of(Kind::Pump)));
    }

    #[test]
    fn a_piece_slides_or_turns_by_parts() {
        let rest = Pose::new(Vec3::new(0.0, 0.1, 0.0), Quat::IDENTITY);
        assert_eq!(PIECE.moved(rest, 0.0), rest);
        let half = PIECE.moved(rest, 0.5).position;
        assert!(half.distance(Vec3::new(0.0, 0.1, -0.03)) < 1e-6);
        let turns = Piece {
            way: [0.0; 3],
            turn: [0.0, 0.0, FRAC_PI_2],
            ..PIECE
        };
        let up = turns
            .moved(rest, 1.0)
            .rotation
            .rotate(Vec3::new(1.0, 0.0, 0.0));
        assert!(up.distance(Vec3::new(0.0, 1.0, 0.0)) < 1e-5);
    }

    #[test]
    fn each_weapon_is_there_once_and_makes_sense() {
        for (i, a) in ARMS.iter().enumerate() {
            assert!(ARMS[..i].iter().all(|b| b.id != a.id), "{}", a.id);
            assert_ne!(a.kind, Kind::Simple, "{}", a.id);
            let how = a.mechanism();
            let moves = how.action != Action::None || how.feed == Feed::Cylinder;
            assert!(moves || a.action.is_none() || how.feed == Feed::Barrel);
        }
    }
}

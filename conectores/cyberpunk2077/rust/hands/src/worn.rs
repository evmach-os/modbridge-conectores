//! Como cada coisa fica no corpo: em que osso, onde e virada para onde. Cada lugar tem uma linha para cada tipo de coisa que se guarda nele.

use mb_vr::math::{Quat, Vec3};

use crate::body::Place;
use crate::holster::Piece;

/// O que está à vista num lugar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Weapon(Piece),
    Grenade,
    Ammo,
    Injector,
}

/// Quantos ossos seguram as coisas.
pub const BONES: usize = 3;

/// Os ossos que seguram as coisas, na ordem em que a pose os informa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bone {
    Chest,
    Hips,
    /// O do braço da arma.
    Arm,
}

/// Direita, frente e cima do corpo, em metros.
type V = [f32; 3];

/// Um lugar para um tipo de coisa. As direções são as do modelo: numa arma de fogo, `front` é o cano e `top` a mira; numa branca, `top` é a lâmina e `front`
/// o fio.
#[derive(Debug, Clone, Copy)]
pub struct Hold {
    pub place: Place,
    fits: fn(Kind) -> bool,
    pub bone: Bone,
    /// A partir do osso.
    at: V,
    front: V,
    top: V,
    /// Quanto do cabo até onde a mão a pega, contra o cano: numa arma longa nas costas é a coronha que está ao alcance.
    grab: f32,
}

const DOWN: V = [0.0, 0.0, -1.0];

fn pistol(kind: Kind) -> bool {
    kind == Kind::Weapon(Piece::Pistol)
}
fn long(kind: Kind) -> bool {
    kind == Kind::Weapon(Piece::Long)
}
fn blade(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Weapon(Piece::Knife | Piece::Club | Piece::Great)
    )
}

const fn hold(place: Place, fits: fn(Kind) -> bool, bone: Bone) -> Hold {
    Hold {
        place,
        fits,
        bone,
        at: [0.0; 3],
        front: [0.0, 1.0, 0.0],
        top: [0.0, 0.0, 1.0],
        grab: 0.0,
    }
}

const fn turned(hold: Hold, at: V, front: V, top: V) -> Hold {
    Hold {
        at,
        front,
        top,
        ..hold
    }
}

const fn by_the_stock(hold: Hold) -> Hold {
    Hold { grab: 0.25, ..hold }
}

/// Para destros; o canhoto é o espelho.
pub const HOLDS: [Hold; 16] = {
    use Place::*;
    [
        // Cano para baixo, cabo para trás, junto ao quadril.
        turned(
            hold(Hip, pistol, Bone::Hips),
            [0.165, 0.03, 0.01],
            DOWN,
            [0.0, 1.0, 0.0],
        ),
        // Saque cruzado: o cabo vai à frente.
        turned(
            hold(OtherHip, pistol, Bone::Hips),
            [-0.165, 0.03, 0.01],
            DOWN,
            [0.0, -1.0, 0.0],
        ),
        // Cabo à frente, lâmina para trás e para baixo, fio para cima.
        turned(
            hold(OtherHip, blade, Bone::Hips),
            [-0.17, 0.11, 0.06],
            [0.0, -0.6, 0.8],
            [0.0, -0.8, -0.6],
        ),
        // Deitada no peito, cabo para cima e para o meio.
        turned(
            hold(OtherChest, blade, Bone::Chest),
            [-0.08, 0.245, 0.04],
            [-0.94, 0.0, 0.35],
            [-0.35, 0.0, -0.94],
        ),
        // As longas cruzam nas costas, uma por cima da outra, com a coronha abaixo do ombro.
        by_the_stock(turned(
            hold(Shoulder, long, Bone::Chest),
            [0.09, -0.08, -0.13],
            [-0.42, 0.0, -0.91],
            [-0.91, 0.0, 0.42],
        )),
        by_the_stock(turned(
            hold(OtherShoulder, long, Bone::Chest),
            [-0.09, -0.13, -0.13],
            [0.42, 0.0, -0.91],
            [0.91, 0.0, 0.42],
        )),
        by_the_stock(turned(
            hold(Back, long, Bone::Chest),
            [-0.10, -0.18, -0.22],
            [0.5, 0.0, -0.87],
            [0.87, 0.0, 0.5],
        )),
        turned(
            hold(Shoulder, blade, Bone::Chest),
            [0.11, -0.09, 0.03],
            [-0.95, 0.0, 0.3],
            [-0.3, 0.0, -0.95],
        ),
        turned(
            hold(OtherShoulder, blade, Bone::Chest),
            [-0.11, -0.13, 0.03],
            [0.95, 0.0, 0.3],
            [0.3, 0.0, -0.95],
        ),
        turned(
            hold(Back, blade, Bone::Chest),
            [-0.10, -0.17, -0.10],
            [0.87, 0.0, 0.5],
            [0.5, 0.0, -0.87],
        ),
        turned(
            hold(Shoulder, pistol, Bone::Chest),
            [0.10, -0.08, -0.06],
            DOWN,
            [-1.0, 0.0, 0.0],
        ),
        turned(
            hold(OtherShoulder, pistol, Bone::Chest),
            [-0.10, -0.08, -0.06],
            DOWN,
            [1.0, 0.0, 0.0],
        ),
        turned(
            hold(Back, pistol, Bone::Hips),
            [0.0, -0.10, 0.08],
            DOWN,
            [1.0, 0.0, 0.0],
        ),
        turned(
            hold(Chest, grenade, Bone::Chest),
            [0.09, 0.235, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ),
        turned(
            hold(Belly, ammo, Bone::Hips),
            [0.0, 0.18, 0.12],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ),
        turned(
            hold(Arm, injector, Bone::Arm),
            [0.055, 0.0, -0.13],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ),
    ]
};

fn grenade(kind: Kind) -> bool {
    kind == Kind::Grenade
}
fn ammo(kind: Kind) -> bool {
    kind == Kind::Ammo
}
fn injector(kind: Kind) -> bool {
    kind == Kind::Injector
}

/// A posição em [`HOLDS`] desta coisa neste lugar.
pub fn hold_of(place: Place, kind: Kind) -> Option<usize> {
    HOLDS
        .iter()
        .position(|h| h.place == place && (h.fits)(kind))
}

impl Bone {
    pub fn name(self, left_handed: bool) -> &'static str {
        match (self, left_handed) {
            (Self::Chest, _) => "Spine3",
            (Self::Hips, _) => "Hips",
            (Self::Arm, false) => "RightArm",
            (Self::Arm, true) => "LeftArm",
        }
    }

    /// Os eixos do osso no corpo de V, em pé e parado, com o braço caído. Medidos no jogo.
    fn axes(self, left_handed: bool) -> [Vec3; 3] {
        let v = |[x, y, z]: V| Vec3::new(x, y, z);
        match (self, left_handed) {
            (Self::Chest, _) => [v([0.0, 0.0, 1.0]), v([0.0, -1.0, 0.0]), v([1.0, 0.0, 0.0])],
            // O quadril de V parada fica inclinado 27 graus para trás.
            (Self::Hips, _) => [
                v([0.0, -0.46, 0.888]),
                v([0.0, -0.888, -0.46]),
                v([1.0, 0.0, 0.0]),
            ],
            (Self::Arm, false) => [v([0.0, 0.0, 1.0]), v([0.0, 1.0, 0.0]), v([-1.0, 0.0, 0.0])],
            (Self::Arm, true) => [
                v([0.0, 0.0, -1.0]),
                v([0.0, -1.0, 0.0]),
                v([-1.0, 0.0, 0.0]),
            ],
        }
    }
}

impl Hold {
    /// Posição e giro a partir do osso, nos eixos dele.
    pub fn local(&self, left_handed: bool) -> (Vec3, Quat) {
        let side = if left_handed { -1.0 } else { 1.0 };
        let v = |[x, y, z]: V| Vec3::new(x * side, y, z);
        let bone = self.bone.axes(left_handed);
        let into = |p: Vec3| Vec3::new(p.dot(bone[0]), p.dot(bone[1]), p.dot(bone[2]));
        let (front, top) = (unit(v(self.front)), v(self.top));
        let right = unit(front.cross(top));
        let axes = [right, front, right.cross(front)].map(into);
        (into(v(self.at)), Quat::from_axes(axes[0], axes[1], axes[2]))
    }

    /// Onde a mão pega, a partir da origem do modelo, nos eixos dele.
    pub fn grab(&self) -> Vec3 {
        Vec3::new(0.0, -self.grab, 0.0)
    }
}

fn unit(v: Vec3) -> Vec3 {
    v * (1.0 / v.length())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::holster::stow;

    const PIECES: [Piece; 5] = [
        Piece::Knife,
        Piece::Club,
        Piece::Great,
        Piece::Pistol,
        Piece::Long,
    ];

    #[test]
    fn every_set_has_a_slot_each() {
        for a in PIECES {
            for b in PIECES {
                for c in PIECES {
                    let all = [a, b, c];
                    let slots: Vec<_> = stow(all.map(Some))
                        .into_iter()
                        .zip(all)
                        .map(|(place, p)| hold_of(place.unwrap(), Kind::Weapon(p)))
                        .collect();
                    assert!(slots.iter().all(Option::is_some), "{all:?} {slots:?}");
                    assert!(slots[0] != slots[1] && slots[1] != slots[2] && slots[0] != slots[2]);
                }
            }
        }
        for (place, kind) in [
            (Place::Chest, Kind::Grenade),
            (Place::Belly, Kind::Ammo),
            (Place::Arm, Kind::Injector),
        ] {
            assert!(hold_of(place, kind).is_some());
        }
    }

    /// Volta do osso para o corpo: a arma está onde a tabela diz, dos dois lados.
    #[test]
    fn the_bone_puts_it_back_where_the_table_says() {
        for left_handed in [false, true] {
            let side = if left_handed { -1.0 } else { 1.0 };
            for hold in HOLDS {
                let [x, y, z] = hold.bone.axes(left_handed);
                let out = |p: Vec3| x * p.x + y * p.y + z * p.z;
                let (at, turn) = hold.local(left_handed);
                let near = |got: Vec3, [a, b, c]: V, what: &str| {
                    let far = got.distance(Vec3::new(a * side, b, c));
                    assert!(far < 0.01, "{:?} {what} {far}", hold.place);
                };
                near(out(at), hold.at, "lugar");
                near(
                    out(turn.rotate(Vec3::new(0.0, 1.0, 0.0))),
                    hold.front,
                    "frente",
                );
                near(out(turn.rotate(Vec3::new(0.0, 0.0, 1.0))), hold.top, "cima");
            }
        }
    }
}

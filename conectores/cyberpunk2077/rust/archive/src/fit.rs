//! Leva o nosso modelo para o esqueleto do jogo: eixos, altura, proporções e a pose dos braços.

use std::collections::HashMap;

use anyhow::{Context, Result};

use crate::glb::{Model, V3};

/// (nosso osso, o do jogo, o nosso osso seguinte, que dá a direção; vazio = só acompanha)
const LIMBS: &[(&str, &str, &str)] = &[
    ("upperarm", "Arm", "lowerarm"),
    ("lowerarm", "ForeArm", "hand"),
    ("hand", "Hand", "middle_01"),
    ("thigh", "UpLeg", "calf"),
    ("calf", "Leg", "foot"),
    ("foot", "Foot", "ball"),
    ("ball", "ToeBase", ""),
    ("clavicle", "Shoulder", ""),
];
const TRUNK: &[(&str, &str)] = &[
    ("Root", "Hips"),
    ("pelvis", "Hips"),
    ("spine_01", "Spine"),
    ("spine_02", "Spine1"),
    ("spine_03", "Spine2"),
    ("neck_01", "Neck"),
    ("head", "Head"),
];

/// Para cada osso nosso: o do jogo e o osso nosso que dá a direção.
fn table() -> HashMap<String, (String, String)> {
    let mut all: HashMap<_, _> = TRUNK
        .iter()
        .map(|(a, b)| (a.to_string(), (b.to_string(), String::new())))
        .collect();
    for (s, side) in [("l", "Left"), ("r", "Right")] {
        for (ours, game, next) in LIMBS {
            let next = if next.is_empty() {
                String::new()
            } else {
                format!("{next}_{s}")
            };
            all.insert(format!("{ours}_{s}"), (format!("{side}{game}"), next));
        }
        for (ours, game) in [
            ("index", "Index"),
            ("middle", "Middle"),
            ("ring", "Ring"),
            ("pinky", "Pinky"),
            ("thumb", "Thumb"),
        ] {
            // o polegar do jogo tem dois ossos na lista da malha
            let last = if ours == "thumb" { 2 } else { 3 };
            for i in 1..=3 {
                let next = if i < last {
                    format!("{ours}_0{}_{s}", i + 1)
                } else {
                    String::new()
                };
                all.insert(
                    format!("{ours}_0{i}_{s}"),
                    (format!("{side}Hand{game}{}", i.min(last)), next),
                );
            }
        }
    }
    all
}

/// Dos eixos do modelo (Y para cima, olhando para +Z) para os do jogo (Z para cima, olhando para +Y).
fn turn(v: V3) -> V3 {
    [-v[0], v[2], v[1]]
}
fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: V3, b: V3) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub fn unit(a: V3) -> V3 {
    let n = dot(a, a).sqrt();
    if n > 1e-9 {
        a.map(|v| v / n)
    } else {
        [0.0, 0.0, 1.0]
    }
}

type M3 = [V3; 3];
fn apply(m: &M3, v: V3) -> V3 {
    m.map(|row| dot(row, v))
}

/// O menor giro que leva a direção `a` para `b`.
fn rotation(a: V3, b: V3) -> M3 {
    let (v, c) = (cross(a, b), dot(a, b));
    let k = 1.0 / (1.0 + c).max(1e-4);
    [
        [
            c + k * v[0] * v[0],
            k * v[0] * v[1] - v[2],
            k * v[0] * v[2] + v[1],
        ],
        [
            k * v[0] * v[1] + v[2],
            c + k * v[1] * v[1],
            k * v[1] * v[2] - v[0],
        ],
        [
            k * v[0] * v[2] - v[1],
            k * v[1] * v[2] + v[0],
            c + k * v[2] * v[2],
        ],
    ]
}

struct Move {
    from: V3,
    to: V3,
    turn: M3,
    /// Direção de origem do osso e quanto ele estica nela.
    along: V3,
    stretch: f32,
}

/// Troca as posições do modelo pelas do jogo e devolve os nomes dos ossos do jogo, na ordem que os vértices passam a usar.
/// `game`: onde cada osso do jogo está.
pub fn fit(model: &mut Model, game: &HashMap<String, V3>) -> Result<Vec<String>> {
    let table = table();
    let ours: HashMap<&str, V3> = model
        .bones
        .iter()
        .map(|(n, at)| (n.as_str(), turn(*at)))
        .collect();
    let mine = |name: &str| {
        ours.get(name)
            .copied()
            .with_context(|| format!("o modelo não tem o osso {name}"))
    };
    let theirs = |name: &str| {
        game.get(name)
            .copied()
            .with_context(|| format!("o jogo não tem o osso {name}"))
    };
    let tall = |a: V3, b: V3| a[2] - b[2];
    let scale =
        tall(theirs("Neck")?, theirs("LeftFoot")?) / tall(mine("neck_01")?, mine("foot_l")?);

    let mut names: Vec<String> = Vec::new();
    let mut moves = Vec::new();
    for (name, _) in &model.bones {
        let (to, next) = table
            .get(name)
            .with_context(|| format!("osso sem par no jogo: {name}"))?;
        let mut m = Move {
            from: mine(name)?,
            to: theirs(to)?,
            turn: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            along: [0.0; 3],
            stretch: 0.0,
        };
        if name == "Root" {
            m.from = mine("pelvis")?;
        }
        if !next.is_empty() {
            let (a, b) = (sub(mine(next)?, m.from), sub(theirs(&table[next].0)?, m.to));
            m.along = unit(a);
            m.turn = rotation(m.along, unit(b));
            m.stretch = dot(b, b).sqrt() / (dot(a, a).sqrt() * scale) - 1.0;
        }
        let slot = names.iter().position(|n| n == to).unwrap_or_else(|| {
            names.push(to.clone());
            names.len() - 1
        });
        moves.push((m, slot as u16));
    }
    // As pontas dos dedos seguem o giro do osso anterior.
    for i in 0..moves.len() {
        let name = &model.bones[i].0;
        let before = match name.get(..name.len().saturating_sub(4)) {
            Some(stem) if name.contains("_03_") => format!("{stem}02{}", &name[name.len() - 2..]),
            Some(stem) if name.contains("thumb_02_") => {
                format!("{stem}01{}", &name[name.len() - 2..])
            }
            _ => continue,
        };
        if let Some(b) = model.bones.iter().position(|(n, _)| *n == before) {
            moves[i].0.turn = moves[b].0.turn;
        }
    }

    for v in model.parts.iter_mut().flat_map(|p| &mut p.vertices) {
        let (at, normal) = (turn(v.at), turn(v.normal));
        let total: f32 = v.weights.iter().sum();
        let (mut p, mut n) = ([0.0; 3], [0.0; 3]);
        for k in 0..4 {
            let w = if total > 0.0 {
                v.weights[k] / total
            } else {
                f32::from(u8::from(k == 0))
            };
            v.weights[k] = w;
            let (m, slot) = moves
                .get(usize::from(v.bones[k]))
                .context("vértice sem osso")?;
            let d = sub(at, m.from);
            let long = dot(d, m.along) * m.stretch;
            let d = apply(
                &m.turn,
                std::array::from_fn(|i| (d[i] + m.along[i] * long) * scale),
            );
            let r = apply(&m.turn, normal);
            for i in 0..3 {
                p[i] += w * (m.to[i] + d[i]);
                n[i] += w * r[i];
            }
            v.bones[k] = *slot;
        }
        (v.at, v.normal) = (p, unit(n));
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn giro_leva_uma_direcao_a_outra() {
        let (a, b) = (unit([1.0, 0.2, -0.3]), unit([0.1, 1.0, 0.4]));
        let got = apply(&rotation(a, b), a);
        assert!(sub(got, b).iter().all(|d| d.abs() < 1e-5), "{got:?}");
        assert_eq!(turn([1.0, 2.0, 3.0]), [-1.0, 3.0, 2.0]);
    }

    #[test]
    fn todo_osso_tem_par() {
        let t = table();
        assert_eq!(t["thumb_03_l"].0, "LeftHandThumb2");
        assert_eq!(
            t["index_02_r"],
            ("RightHandIndex2".into(), "index_03_r".into())
        );
        assert_eq!(t.len(), 7 + 2 * (8 + 15));
    }
}

//! Quem anda na cena, osso por osso: Leon, quem vai com ele e os inimigos.

use mb_d3d9::link::{Bone, MOST_BONES};
use mb_loader::memory::{Memory, ProcessMemory, is_object_address, module_base};

use super::METRE;
use crate::places::{body, bones};

/// O estoque de personagens: o próprio objeto. Nele, onde começa, quantos cabem e o tamanho de cada um.
const POOL: u64 = 0x007F_DB04;
const START: u64 = 4;
/// Em todo objeto: vivo, morrendo ou saindo, e desenhado.
const FLAGS: usize = 4;
const ALIVE: u32 = 0x601;
const DRAWN: u32 = 2;
/// A matriz de onde ele está, e o osso de que ele sai.
const WORLD: usize = 0x0C;
const PARENT: usize = 0x6C;
/// Um osso, no jogo, e a parte dele que nos serve.
const BONE: usize = 0x1D8;
const HEAD: usize = 0xF8;
/// Os ossos costumam estar em fila: lê vários de uma vez.
const TOGETHER: usize = 16;
const MOST_IN_ONE: usize = 80;
const MOST_IN_POOL: u32 = 512;
/// Mais longe que isto (metros), cada um é pequeno demais para o rastro aparecer.
const FARTHEST: f32 = 45.0;
/// Quanto de carne e roupa há em volta de um osso, e na ponta (cabeça, mão com o que ela segura, pé), em metros.
const AROUND: f32 = 0.32;
const TIP: f32 = 0.36;

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn place(b: &[u8], at: usize) -> [f32; 3] {
    [0, 4, 8].map(|i| f32::from_bits(u32_at(b, at + i)) / METRE)
}

/// Três linhas de quatro números, com o deslocamento no fim.
pub fn matrix(b: &[u8], at: usize) -> [[f32; 4]; 3] {
    let mut m = [0, 16, 32].map(|r| [0, 4, 8, 12].map(|c| f32::from_bits(u32_at(b, at + r + c))));
    m.iter_mut().for_each(|r| r[3] /= METRE);
    m
}

/// A memória lida por último, com vários ossos seguidos.
#[derive(Default)]
struct Shelf {
    from: u64,
    bytes: Vec<u8>,
}

impl Shelf {
    fn bone(&mut self, at: u64) -> Option<&[u8]> {
        let inside = |s: &Self| {
            let skip = at.checked_sub(s.from)? as usize;
            (skip + HEAD <= s.bytes.len()).then_some(skip)
        };
        if inside(self).is_none() {
            self.from = at;
            self.bytes.resize(TOGETHER * BONE, 0);
            if !ProcessMemory.read(at, &mut self.bytes) {
                self.bytes.truncate(HEAD);
                if !ProcessMemory.read(at, &mut self.bytes) {
                    self.bytes.clear();
                    return None;
                }
            }
        }
        inside(self).map(|skip| &self.bytes[skip..skip + HEAD])
    }
}

struct One {
    address: u64,
    foot: [f32; 3],
    first: u64,
}

fn one(address: u64) -> Option<One> {
    let head: [u8; HEAD] = ProcessMemory.array(address)?;
    let flags = u32_at(&head, FLAGS);
    let first = u64::from(u32_at(&head, bones::NEXT as usize));
    let shows = flags & ALIVE != 0 && flags & DRAWN != 0 && is_object_address(first);
    shows.then(|| One {
        address,
        foot: place(&head, body::POSITION as usize),
        first,
    })
}

pub fn pool() -> impl Iterator<Item = u64> {
    let numbers: Option<[u8; 12]> = ProcessMemory.array(module_base() + POOL + START);
    let [start, count, each] = numbers.map_or([0; 3], |n| [0, 4, 8].map(|i| u32_at(&n, i)));
    let count = if is_object_address(start.into()) && (0x100..0x8000).contains(&each) {
        count.min(MOST_IN_POOL)
    } else {
        0
    };
    (0..count).map(move |i| u64::from(start) + u64::from(i) * u64::from(each))
}

/// Os ossos de todos, dos mais perto de `eye` aos mais longe, até encher. Os de um corpo ficam juntos.
pub fn bones(eye: [f32; 3]) -> Vec<Bone> {
    let away = |p: [f32; 3]| (0..3).map(|i| (p[i] - eye[i]).powi(2)).sum::<f32>().sqrt();
    let player = crate::game::player();
    let mut all: Vec<_> = (pool().filter(|a| Some(*a) != player))
        .chain(player)
        .filter_map(one)
        .map(|o| (away(o.foot), o))
        .filter(|(d, _)| *d < FARTHEST)
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut out, mut shelf) = (Vec::with_capacity(MOST_BONES), Shelf::default());
    for (_, o) in all {
        let from = out.len();
        body_bones(&o, &mut shelf, &mut out);
        if out.len() > MOST_BONES {
            // Meio corpo seria pior que nenhum.
            out.truncate(from);
            break;
        }
    }
    out
}

fn body_bones(o: &One, shelf: &mut Shelf, out: &mut Vec<Bone>) {
    struct Part {
        address: u64,
        parent: u64,
        world: [[f32; 4]; 3],
        ends: bool,
    }
    let mut parts: Vec<Part> = Vec::with_capacity(32);
    let mut at = o.first;
    while is_object_address(at) && parts.len() < MOST_IN_ONE {
        let Some(b) = shelf.bone(at) else { break };
        parts.push(Part {
            address: at,
            parent: u32_at(b, PARENT).into(),
            world: matrix(b, WORLD),
            ends: true,
        });
        at = u32_at(b, bones::NEXT as usize).into();
    }
    let middle = |w: &[[f32; 4]; 3]| w.map(|r| r[3]);
    let mut add = |index: usize, world, end, radius| {
        out.push(Bone {
            body: o.address as u32,
            index: index as u32,
            world,
            end,
            radius,
            floor: o.foot[1],
        });
    };
    for i in 0..parts.len() {
        let parent = parts.iter().position(|p| p.address == parts[i].parent);
        if let Some(p) = parent {
            parts[p].ends = false;
            add(i, parts[p].world, middle(&parts[i].world), AROUND);
        }
    }
    for (i, p) in parts.iter().enumerate().filter(|(_, p)| p.ends) {
        add(i + MOST_IN_ONE, p.world, middle(&p.world), TIP);
    }
}

/// Para provas: quantos ossos vão, e quem são os mais perto.
#[cfg(debug_assertions)]
pub fn told(from: [f32; 3]) -> (usize, String) {
    let from = from.map(|v| v / METRE);
    let away = |p: [f32; 3]| (0..3).map(|i| (p[i] - from[i]).powi(2)).sum::<f32>().sqrt();
    let mut near: Vec<_> = (pool().filter_map(one))
        .map(|o| {
            let kind = ProcessMemory.u8(o.address + 0x100).unwrap_or_default();
            (away(o.foot), kind, o.foot.map(|v| (v * METRE) as i32))
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let shown: Vec<_> = (near.iter().take(4))
        .map(|(d, kind, at)| format!("tipo {kind:02x} a {d:.1} m em {at:?}"))
        .collect();
    (
        bones(from).len(),
        format!("{}: {}", near.len(), shown.join(", ")),
    )
}

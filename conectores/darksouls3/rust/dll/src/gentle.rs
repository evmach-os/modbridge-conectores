//! O corpo de um amigo golpeia, e o inimigo reage, mas o golpe dele não tira vida aqui: quem conta o dano é o jogo do amigo.
//!
//! O dano de cada um passa pelas contas dos efeitos presos nele. Todo humano tem um efeito que não muda nada e nunca acaba; no corpo do
//! amigo, ele passa a apontar para uma cópia nossa da linha, com o ataque em zero. A tabela do jogo, que vale também para a pessoa, fica
//! como é.
//!
//! Quem ajuda a pessoa (um sinal branco) é um só na sala, o de quem hospeda. No jogo de um convidado ele é a cópia: não tira vida, também não a
//! perde, e não morre. A vida dele vem de lá.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use mb_loader::memory::{Memory, ProcessMemory};

use crate::{objects, params, terms, world};

/// O efeito que todo humano tem, e o tamanho de uma linha da tabela.
const EFFECT: u32 = 139_990;
const LINE: usize = 0x320;
/// O ataque físico, mágico, de fogo, de raio e de trevas.
const ATTACK: [usize; 5] = [0x48, 0x4C, 0x50, 0x54, 0x1E4];
/// Quanto passa de cada dano que ele leva: corte, batida, estocada, comum, mágico, de fogo, de raio e de trevas.
const TAKEN: [usize; 8] = [0x1C, 0x20, 0x24, 0x28, 0x2C, 0x30, 0x34, 0x1D4];
/// O primeiro bit: quem o tem não morre.
const NO_DEATH: usize = 0x162;
/// No personagem, a lista dos efeitos presos; em cada um, a linha e o próximo.
pub const EFFECTS: u64 = 0x11C8;
const FIRST: u64 = 0x08;
pub const NODE_LINE: u64 = 0x68;
const NODE_NEXT: u64 = 0x78;
const MOST: usize = 128;

/// A linha do jogo, a sem ataque e a da cópia. As nossas ficam até o jogo fechar: um efeito pode apontar para elas a qualquer momento.
static LINES: OnceLock<Option<[u64; 3]>> = OnceLock::new();
/// Os corpos dos amigos, pelo número deles no mundo.
static WHO: Mutex<Option<HashSet<u32>>> = Mutex::new(None);
/// As cópias de quem ajuda, pelo número delas no mundo.
static COPIES: Mutex<Option<HashMap<u32, Copied>>> = Mutex::new(None);
/// A sala guia a cada passo. Sem isto por este tempo, ele volta a ser do jogo daqui.
const GUIDED: Duration = Duration::from_secs(1);

struct Copied {
    chr: u64,
    /// Até quando a sala a guia.
    until: Instant,
    /// Ela não tinha o efeito, e já o pedimos.
    asked: bool,
}

fn who() -> MutexGuard<'static, Option<HashSet<u32>>> {
    WHO.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A linha sem ataque. `None` = esta tabela não é a que conhecemos.
fn harmless(line: &[u8]) -> Option<Vec<u8>> {
    without(line, &ATTACK)
}

/// A da cópia: nem tira, nem perde vida, nem morre.
fn untouched(line: &[u8]) -> Option<Vec<u8>> {
    let mut ours = without(&harmless(line)?, &TAKEN)?;
    *ours.get_mut(NO_DEATH)? |= 1;
    Some(ours)
}

fn without(line: &[u8], rates: &[usize]) -> Option<Vec<u8>> {
    let mut ours = line.to_vec();
    for &at in rates {
        let rate = ours.get_mut(at..at + 4)?;
        (rate == 1f32.to_le_bytes()).then_some(())?;
        rate.copy_from_slice(&0f32.to_le_bytes());
    }
    Some(ours)
}

fn lines() -> Option<[u64; 3]> {
    let tables = objects::get(objects::PARAMS)?;
    *LINES.get_or_init(|| {
        let m = &ProcessMemory;
        let game = params::line(m, tables, params::EFFECTS, EFFECT);
        let both = game.and_then(|game| {
            let line = m.block(game, LINE)?;
            let put = |ours: Vec<u8>| {
                // Alinhada como as do jogo.
                let room: &'static mut [u128] = vec![0u128; LINE / 16].leak();
                let at = room.as_mut_ptr().expose_provenance() as u64;
                m.write(at, &ours).then_some(at)
            };
            Some([game, put(harmless(&line)?)?, put(untouched(&line)?)?])
        });
        if both.is_none() {
            tracing::warn!("os golpes dos amigos tiram vida aqui: esta versão do jogo é outra");
        }
        both
    })
}

/// Os efeitos presos neste personagem.
pub fn nodes<M: Memory>(m: &M, chr: u64) -> impl Iterator<Item = u64> {
    let first = m.ptr(chr + EFFECTS).and_then(|all| m.ptr(all + FIRST));
    std::iter::successors(first, |node| m.ptr(node + NODE_NEXT)).take(MOST)
}

/// Onde, no corpo, há um efeito que aponta para `line`.
fn find<M: Memory>(m: &M, chr: u64, line: u64) -> Vec<u64> {
    nodes(m, chr)
        .map(|node| node + NODE_LINE)
        .filter(|at| m.ptr(*at) == Some(line))
        .collect()
}

fn swap(chr: u64, from: u64, to: u64) {
    for at in find(&ProcessMemory, chr, from) {
        ProcessMemory.write(at, &to.to_le_bytes());
    }
}

pub fn add(id: u32) {
    who().get_or_insert_default().insert(id);
}

/// A cada quadro, na linha do jogo: o efeito pode ter sido preso de novo.
pub fn keep(chr: u64, id: u32) {
    let ours = who().as_ref().is_some_and(|all| all.contains(&id));
    if ours && let Some([game, harmless, _]) = lines() {
        swap(chr, game, harmless);
    }
}

/// A sala guia esta cópia de quem ajuda.
pub fn copy(chr: u64, id: u32) {
    let mut all = COPIES.lock().unwrap_or_else(PoisonError::into_inner);
    let until = Instant::now() + GUIDED;
    let all = all.get_or_insert_default();
    let asked = all.get(&id).is_some_and(|c| c.chr == chr && c.asked);
    all.insert(id, Copied { chr, until, asked });
}

/// A cada quadro, na linha do jogo.
pub fn keep_copies() {
    let mut all = COPIES.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(all) = all.as_mut().filter(|all| !all.is_empty()) else {
        return;
    };
    let Some([game, _, copy]) = lines() else {
        return;
    };
    let (m, now) = (&ProcessMemory, Instant::now());
    all.retain(|id, c| {
        if m.u32(c.chr + world::CHR_HANDLE) != Some(*id) {
            return false;
        }
        if now >= c.until {
            swap(c.chr, copy, game);
            return false;
        }
        let has = |line| !find(m, c.chr, line).is_empty();
        if !c.asked && !has(copy) && !has(game) {
            c.asked = true;
            tracing::info!("a cópia de quem ajuda ({id:x}) não tinha o efeito: pedido ao jogo");
            // SAFETY: isto é um quadro do jogo, e o personagem está nele agora.
            unsafe { terms::give(c.chr, EFFECT) };
        }
        swap(c.chr, game, copy);
        true
    });
}

/// Antes de o corpo sair do mundo, num quadro do jogo.
pub fn undo(chr: u64) {
    if let Some(Some([game, harmless, _])) = LINES.get() {
        swap(chr, *harmless, *game);
    }
}

pub fn forget(id: u32) {
    if let Some(all) = who().as_mut() {
        all.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_loader::fake::{BASE, Fake};

    #[test]
    fn only_the_attack_becomes_zero() {
        let line: Vec<u8> = (0..LINE / 4).flat_map(|_| 1f32.to_le_bytes()).collect();
        let ours = harmless(&line).unwrap();
        let changed: Vec<usize> = (0..LINE)
            .step_by(4)
            .filter(|i| ours[*i..i + 4] != line[*i..i + 4])
            .collect();
        assert_eq!(changed, ATTACK);
        let copy = untouched(&line).unwrap();
        assert!(
            ATTACK
                .iter()
                .chain(&TAKEN)
                .all(|i| copy[*i..i + 4] == [0; 4])
        );
        assert_eq!(copy[NO_DEATH] & 1, 1);
        assert!(harmless(&[0; LINE]).is_none() && harmless(&line[..0x100]).is_none());
    }

    #[test]
    fn the_effect_is_found_in_the_list() {
        let m = Fake::new(0x4000);
        let (chr, all) = (BASE, BASE + 0x2000);
        assert!(find(&m, chr, BASE + 0x3000).is_empty());
        m.pointer(chr + EFFECTS, all);
        let nodes = [BASE + 0x2100, BASE + 0x2200];
        m.pointer(all + FIRST, nodes[0]);
        m.pointer(nodes[0] + NODE_LINE, BASE + 0x3800);
        m.pointer(nodes[0] + NODE_NEXT, nodes[1]);
        m.pointer(nodes[1] + NODE_LINE, BASE + 0x3000);
        // Uma lista que dá a volta não prende o jogo.
        m.pointer(nodes[1] + NODE_NEXT, nodes[0]);
        let found: HashSet<u64> = find(&m, chr, BASE + 0x3000).into_iter().collect();
        assert_eq!(found, HashSet::from([nodes[1] + NODE_LINE]));
    }
}

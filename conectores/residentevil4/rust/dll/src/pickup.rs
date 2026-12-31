//! Pegar itens direto. O jogo para a cada item, mostra-o numa tela escura e pergunta "sim ou não". Aqui munição, granadas, ervas,
//! dinheiro e as pedras pequenas vão para a maleta na hora, com um aviso no canto. Armas, itens de história e tesouros seguem com a tela
//! deles; e o que não cabe abre a maleta, como sempre.
//!
//! A rotina do jogo segue a mesma: só a mensagem dela não aparece, e a resposta já está dada. Os lugares são os do RE4 UHD Modern
//! Controls (licença MIT; ver `AVISOS-DE-TERCEIROS.md`).

use std::sync::atomic::{AtomicBool, AtomicU16, AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use mb_loader::hooks::InlineHook;
use mb_loader::memory::{Memory, ProcessMemory, module_base};

use crate::calls::{Call, redirect};
use crate::places::pickup::*;

/// Quanto tempo o aviso fica.
const SHOWN: Duration = Duration::from_millis(2200);

static START_OLD: AtomicUsize = AtomicUsize::new(0);
static HOOK: Mutex<Option<InlineHook>> = Mutex::new(None);
/// O item que está sendo pego.
static ITEM: AtomicU16 = AtomicU16::new(0);
/// A pergunta não apareceu, e a resposta é sim.
static YES: AtomicBool = AtomicBool::new(false);
static NOTICE: Mutex<Notice> = Mutex::new(Notice::None);

#[derive(Clone, Copy)]
enum Notice {
    None,
    /// A partida ainda não voltou.
    Waiting(u16),
    Shown(Instant),
}

/// Pelo tipo e pelo número: o que se pega sem parar para ver.
fn everyday(kind: u8, item: u16) -> bool {
    match kind {
        // Munição, granada, consumível, dinheiro.
        2 | 3 | 6 | 8 => true,
        // Dos tesouros e pedras, só os que não encaixam em nada.
        5 | 12 => SMALL_STONES.contains(&item),
        _ => false,
    }
}

pub fn start() -> Result<(), String> {
    let base = module_base();
    let odd = || "pegar direto: o código do jogo não é o esperado".to_string();
    let (at, code) = START;
    let known = (code.iter().enumerate())
        .all(|(i, b)| ProcessMemory.array::<1>(base + at + i as u64) == Some([*b]));
    if !known {
        return Err(odd());
    }
    // SAFETY: a função conferida acima, com a assinatura do desvio; o original é guardado antes da troca.
    let mut hook = unsafe { InlineHook::new((base + at) as usize, begin as *const () as usize) }
        .map_err(|e| e.to_string())?;
    START_OLD.store(hook.trampoline(), Release);
    let to = |at, to, ours| Call { at, to, ours };
    let mut calls: Vec<Call> = (MESSAGES.iter())
        .map(|at| to(*at, SAY, say as *const () as usize))
        .collect();
    calls.push(to(LOOK_AT, LOOK, look as *const () as usize));
    calls.extend(STORES.map(|at| to(at, STORE, store as *const () as usize)));
    if !redirect(&calls) {
        return Err(odd());
    }
    // SAFETY: como acima. Sem ele nenhum item é "de todo dia", e as telas do jogo seguem.
    unsafe { hook.install() }.map_err(|e| e.to_string())?;
    *HOOK.lock().unwrap_or_else(PoisonError::into_inner) = Some(hook);
    Ok(())
}

fn at(place: u64) -> usize {
    (module_base() + place) as usize
}

/// O tipo de um item.
fn kind(item: u16) -> u8 {
    let mut about = [0u8; 32];
    // SAFETY: a função do jogo que preenche os dados de um item (menos de 32 bytes).
    unsafe {
        std::mem::transmute::<usize, unsafe extern "C" fn(u32, *mut u8)>(at(ABOUT))(
            u32::from(item),
            about.as_mut_ptr(),
        );
    }
    about[2]
}

/// O jogo começa a pegar um item (`entry`).
unsafe extern "C" fn begin(entry: u32) -> u32 {
    ITEM.store(
        ProcessMemory
            .u32(u64::from(entry) + ENTRY_ITEM)
            .unwrap_or_default() as u16,
        Relaxed,
    );
    YES.store(false, Relaxed);
    // SAFETY: o original tem esta assinatura.
    unsafe {
        std::mem::transmute::<usize, unsafe extern "C" fn(u32) -> u32>(START_OLD.load(Acquire))(
            entry,
        )
    }
}

type Say = unsafe extern "thiscall" fn(u32, u32, i32, i32, u32, u32, u32, u32) -> u32;

/// A mensagem da tela de pegar.
unsafe extern "thiscall" fn say(
    this: u32,
    text: u32,
    x: i32,
    y: i32,
    how: u32,
    slot: u32,
    color: u32,
    layout: u32,
) -> u32 {
    let item = ITEM.load(Relaxed);
    if everyday(kind(item), item) {
        if how & QUESTION != 0 {
            YES.store(true, Relaxed);
            ProcessMemory.write(module_base() + ANSWER, &[1]);
        } else {
            tell(item);
        }
        return 0;
    }
    // SAFETY: a função chamada aqui antes, com os mesmos argumentos.
    unsafe {
        std::mem::transmute::<usize, Say>(at(SAY))(this, text, x, y, how, slot, color, layout)
    }
}

/// O item na tela escura: entre ela e a resposta o jogo espera um quadro, e a resposta se perderia.
unsafe extern "thiscall" fn look(this: u32, item: u32, model: u32, how: u32) {
    if YES.load(Relaxed) {
        ProcessMemory.write(module_base() + ANSWER, &[1]);
    }
    // SAFETY: como em `say`.
    unsafe {
        std::mem::transmute::<usize, unsafe extern "thiscall" fn(u32, u32, u32, u32)>(at(LOOK))(
            this, item, model, how,
        );
    }
}

/// Guarda na maleta. A resposta é se coube.
unsafe extern "C" fn store(item: u32, count: u32, case: i32) -> u8 {
    // SAFETY: como em `say`.
    let fits = unsafe {
        std::mem::transmute::<usize, unsafe extern "C" fn(u32, u32, i32) -> u8>(at(STORE))(
            item, count, case,
        )
    };
    if YES.swap(false, Relaxed) {
        ProcessMemory.write(module_base() + ANSWER, &[0]);
        if fits == 1 {
            let item = item as u16;
            // O som que a maleta faz com cada tipo.
            let sound = match kind(item) {
                1 | 3 => 0x0F,
                2 => 0x11,
                _ => 0x13,
            };
            // SAFETY: a função de som que a própria rotina chama, do mesmo jeito.
            unsafe {
                type Sound = unsafe extern "C" fn(u32, u32, u32, u32, u32, u32) -> u32;
                std::mem::transmute::<usize, Sound>(at(SOUND))(0, sound, 0, 0, 0, 0);
            }
            tell(item);
        }
    }
    fits
}

/// Nas provas, quantos foram pegos direto.
#[cfg(debug_assertions)]
pub static TOOK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn tell(item: u16) {
    #[cfg(debug_assertions)]
    TOOK.fetch_add(1, Relaxed);
    *NOTICE.lock().unwrap_or_else(PoisonError::into_inner) = Notice::Waiting(item);
}

/// Uma vez por quadro: o aviso do que foi pego, com as palavras do próprio jogo. Ele some se a partida para (maleta, porta, cena).
pub fn step(playing: bool) {
    let mut notice = NOTICE.lock().unwrap_or_else(PoisonError::into_inner);
    let this = at(MESSAGES_OBJECT) as u32;
    match *notice {
        Notice::Waiting(item) if playing => {
            // SAFETY: a função das mensagens, na thread do jogo, num lugar que a partida não usa; sem parar o jogo (0x80).
            unsafe {
                std::mem::transmute::<usize, Say>(at(SAY))(this, GOT, 36, 300, 0xF1, SLOT, 0, 5);
            }
            let place = module_base() + MESSAGES_OBJECT + 8 + u64::from(SLOT) * 0x100 + 0x1E;
            ProcessMemory.write(place, &item.to_le_bytes());
            *notice = Notice::Shown(Instant::now());
        }
        Notice::Shown(since) if !playing || since.elapsed() > SHOWN => {
            // SAFETY: como acima.
            unsafe {
                std::mem::transmute::<usize, unsafe extern "thiscall" fn(u32, u32)>(at(UNSAY))(
                    this, SLOT,
                );
            }
            *notice = Notice::None;
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_everyday_things_go_without_the_screen() {
        assert!(everyday(2, 4) && everyday(8, 119) && everyday(12, SMALL_STONES[0]));
        assert!(!everyday(1, 44) && !everyday(5, 88) && !everyday(4, 123));
    }
}

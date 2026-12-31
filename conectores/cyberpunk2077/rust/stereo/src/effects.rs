//! Efeitos de câmera de cinema que em VR só atrapalham: escurecem e borram as bordas, ou separam as cores.
//!
//! O jogo tem um interruptor interno para cada um, além da opção do menu, e consulta os dois a cada quadro. Aqui só o
//! interno muda, e volta depois: a escolha do jogador no menu não é tocada.

use std::sync::atomic::{AtomicU8, Ordering::*};
use std::sync::{Mutex, PoisonError};

use mb_cyberpunk_rtti::memory::{Memory, ProcessMemory, module_base};

use crate::layout::{Code, hash};

/// O trecho que consulta os interruptores.
const READER: Code = Code {
    name: "consulta dos efeitos",
    rva: 0x342_B388,
    len: 0x1BB,
    sha256: "85f583c74d54b016484c26af33874ebe0b2b47448353dc9ca52c072f1c94bf75",
};

/// Nome do interruptor e endereço dele. O nome está em +8 e o valor em +0x30.
const EFFECTS: [(&str, u32); 6] = [
    ("FilmGrain", 0x4CD_FB18),
    ("ImageBasedFlares", 0x4CD_FDB8),
    ("ChromaticAberration", 0x4CD_FDF0),
    ("Vignette", 0x4CD_FE28),
    ("DepthOfField", 0x4CD_FE60),
    ("MotionBlur", 0x4CD_FED0),
];
const NAME: u64 = 8;
const VALUE: u64 = 0x30;

/// O que cada um valia antes.
static BEFORE: Mutex<Option<[u8; EFFECTS.len()]>> = Mutex::new(None);

/// Desliga os efeitos. Em erro nada muda, e o texto diz o motivo. Repetir não faz mal.
pub fn hide() -> Result<(), String> {
    let base = module_base();
    if hash(&ProcessMemory, base, &READER).as_deref() != Some(READER.sha256) {
        return Err("o código do jogo que consulta os efeitos não é o esperado".into());
    }
    // SAFETY: o código conferido lê exatamente estes endereços, que existem até o processo acabar.
    unsafe { hide_in(base) }
}

/// Devolve os valores de antes.
pub fn restore() {
    // SAFETY: só escreve o que [`hide`] conferiu e guardou.
    unsafe { restore_in(module_base()) }
}

unsafe fn value(base: u64, rva: u32) -> &'static AtomicU8 {
    let at = base + u64::from(rva) + VALUE;
    // SAFETY: garantido por quem chama.
    unsafe { AtomicU8::from_ptr(std::ptr::with_exposed_provenance_mut(at as usize)) }
}

unsafe fn hide_in(base: u64) -> Result<(), String> {
    let mut before = BEFORE.lock().unwrap_or_else(PoisonError::into_inner);
    if before.is_some() {
        return Ok(());
    }
    let mut found = [0; EFFECTS.len()];
    for ((name, rva), found) in EFFECTS.iter().zip(&mut found) {
        let object = base + u64::from(*rva);
        let text = ProcessMemory
            .u64(object + NAME)
            .and_then(|p| ProcessMemory.block(p, name.len() + 1));
        let same = text.is_some_and(|t| t.strip_suffix(&[0]) == Some(name.as_bytes()));
        match ProcessMemory.u8(object + VALUE) {
            Some(v @ 0..=1) if same => *found = v,
            _ => return Err(format!("o interruptor {name} não está onde deveria")),
        }
    }
    for (_, rva) in EFFECTS {
        // SAFETY: contrato desta função.
        unsafe { value(base, rva) }.store(0, SeqCst);
    }
    *before = Some(found);
    Ok(())
}

unsafe fn restore_in(base: u64) {
    let mut before = BEFORE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(values) = before.take() {
        for ((_, rva), v) in EFFECTS.into_iter().zip(values) {
            // SAFETY: contrato desta função.
            unsafe { value(base, rva) }.store(v, SeqCst);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desliga_devolve_e_recusa_outro_objeto() {
        let mut game = vec![0u64; 0x4CE_0000 / 8];
        let base = game.as_mut_ptr().expose_provenance() as u64;
        let names: Vec<std::ffi::CString> = EFFECTS
            .iter()
            .map(|(n, _)| std::ffi::CString::new(*n).unwrap())
            .collect();
        let put = |i: usize, name: &std::ffi::CString, v: u8| {
            let object = (base + u64::from(EFFECTS[i].1)) as usize;
            // SAFETY: dentro de `game`.
            unsafe {
                std::ptr::with_exposed_provenance_mut::<usize>(object + 8)
                    .write(name.as_ptr().expose_provenance());
                std::ptr::with_exposed_provenance_mut::<u8>(object + 0x30).write(v);
            }
        };
        // SAFETY: dentro de `game`.
        let values = || EFFECTS.map(|(_, rva)| unsafe { value(base, rva) }.load(SeqCst));
        // O jogador já tinha dois desligados.
        let chosen = [1, 0, 1, 1, 0, 1];
        for i in 0..6 {
            put(i, &names[i], chosen[i]);
        }
        // SAFETY: `game` tem todos os objetos.
        unsafe {
            hide_in(base).unwrap();
            assert_eq!(values(), [0; 6]);
            hide_in(base).unwrap();
            restore_in(base);
            assert_eq!(values(), chosen);
            restore_in(base);
            assert_eq!(values(), chosen);
            // Um nome diferente: nenhum deles muda.
            put(5, &names[0], 1);
            assert!(hide_in(base).unwrap_err().contains("MotionBlur"));
            assert_eq!(values(), chosen);
        }
    }
}

//! A suavização de bordas do jogo sai só enquanto a imagem na tela vem mesmo do DLSS do mod.
//!
//! A do jogo mistura cada quadro com os anteriores, sem saber do tremor que o DLSS pede: com as duas, a imagem treme; sem nenhuma, ela
//! fica serrilhada. O jogo reaplica as opções de imagem a cada quadro, e é ali que a dela muda, como no menu de opções. O arquivo e o menu
//! continuam com a escolha da pessoa.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};

use mb_loader::filelog::FileLog;
use mb_loader::memory::module_base;

use crate::awake::hook;

/// Recebe as opções de imagem do quadro: quem desenha, e doze números.
const APPLY: u64 = 0x2_3660;
const APPLY_CODE: [u8; 16] = [
    0x80, 0xB9, 0x50, 0x53, 0x00, 0x00, 0x00, 0x75, 0x6B, 0x8B, 0x02, 0x89, 0x81, 0x20, 0x53, 0x00,
];
const OPTIONS: usize = 12;
/// A suavização, entre elas: 0 = desligada, 3 = ligada.
const SMOOTH: usize = 1;

type Options = [i32; OPTIONS];
type Apply = unsafe extern "system" fn(usize, *const Options);

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// A do jogo está fora agora, para o log.
static OUT: AtomicBool = AtomicBool::new(false);

fn with(mut all: Options, dlss: bool) -> Options {
    if dlss {
        all[SMOOTH] = 0;
    }
    all
}

unsafe extern "system" fn apply(who: usize, options: *const Options) {
    let dlss = mb_d3d11::feed::enlarges();
    // SAFETY: os argumentos são os que o jogo passou; as opções são lidas, e não mudadas, por quem as recebe.
    unsafe {
        let theirs = options.read_unaligned();
        if OUT.swap(dlss, Relaxed) != dlss {
            tracing::info!(
                "suavização do jogo: {}",
                match (dlss, theirs[SMOOTH] != 0) {
                    (true, _) => "fora, o DLSS faz a dele",
                    (false, true) => "de volta, sem o DLSS na tela",
                    (false, false) => "desligada, como a pessoa deixou",
                }
            );
        }
        let original: Apply = std::mem::transmute(ORIGINAL.load(Acquire));
        original(who, &with(theirs, dlss));
    }
}

pub fn start(log: &FileLog) {
    let at = module_base() as u64 + APPLY;
    if !hook(at, APPLY_CODE, apply as *const () as usize, &ORIGINAL) {
        log.line("a suavização do jogo fica ligada junto com o DLSS: esta versão do jogo é outra");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_smoothing_goes_and_only_with_the_dlss_on_screen() {
        let theirs: Options = [3, 3, 2, 1, 1, 2, 2, 2, 3, 2, 2, 1];
        assert_eq!(with(theirs, false), theirs);
        let ours = with(theirs, true);
        assert_eq!(ours[SMOOTH], 0);
        let rest = |o: Options| o.into_iter().enumerate().filter(|(i, _)| *i != SMOOTH);
        assert!(rest(ours).eq(rest(theirs)));
    }
}

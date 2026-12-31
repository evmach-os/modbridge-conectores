//! O botão que o aviso da tela mostra ("abrir", "pular"): no controle, quem usa é o A, e o jogo desenharia o X dele.

use std::sync::atomic::{AtomicU8, Ordering::*};

use mb_loader::memory::{Memory, ProcessMemory, module_base};

use crate::places::prompt::*;

/// O desenho que pusemos por último; 0, o do jogo.
static SHOWN: AtomicU8 = AtomicU8::new(0);

/// `ours`: o controle está com os nossos botões.
pub fn step(ours: bool) {
    let base = module_base();
    // No teclado o desenho do jogo já é o da tecla certa.
    let pad = matches!(ProcessMemory.u32(base + LAST_USED), Some(2 | 3));
    let icon = if ours && pad { icon_a() } else { ICON_USE };
    if SHOWN.swap(icon, Relaxed) == icon {
        return;
    }
    // Só se o que está lá é o que conhecemos.
    if matches!(
        ProcessMemory.u8(base + ICON_OF_USE),
        Some(ICON_USE | ICON_A)
    ) || cfg!(debug_assertions)
    {
        ProcessMemory.write(base + ICON_OF_USE, &[icon]);
        // O aviso que já está na tela é refeito.
        ProcessMemory.write(base + LAST_KIND, &[0]);
    }
}

fn icon_a() -> u8 {
    // Nas provas, um desenho por vez, para ver qual é qual.
    #[cfg(debug_assertions)]
    if std::env::var_os("MODBRIDGE_ICONES").is_some() {
        static SINCE: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        let since = SINCE.get_or_init(std::time::Instant::now).elapsed();
        return (since.as_millis() / 1400 % 0x30) as u8;
    }
    ICON_A
}

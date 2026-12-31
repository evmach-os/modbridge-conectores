//! O tempo que cada gancho nosso gasta dentro do jogo. Só o console de testes liga a medida, e só ele desliga os ganchos, para comparar.

use std::sync::atomic::{AtomicBool, Ordering::*};

use mb_loader::cost::Cost;

pub static SCRIPTS: Cost = Cost::new("roteiros");
pub static AMBUSHES: Cost = Cost::new("emboscadas");
pub static AWAKE: Cost = Cost::new("inimigos acordados");
pub static TARGETS: Cost = Cost::new("alvos dos inimigos");
pub static WALK: Cost = Cost::new("andar e pedidos");
pub static FRAME: Cost = Cost::new("trabalho no quadro");
/// Fora da linha do jogo: não atrasa o quadro, mas ocupa o processador.
pub static READING: Cost = Cost::new("leitura (outra linha)");

#[cfg(debug_assertions)]
pub static ALL: [&Cost; 7] = [
    &SCRIPTS, &AMBUSHES, &AWAKE, &TARGETS, &WALK, &FRAME, &READING,
];

/// Quando cada quadro de poses saiu, para os testes.
#[cfg(debug_assertions)]
pub static SENT: std::sync::Mutex<Vec<std::time::Instant>> = std::sync::Mutex::new(Vec::new());

pub fn sent() {
    #[cfg(debug_assertions)]
    if let Ok(mut all) = SENT.lock() {
        if all.len() > 20_000 {
            all.clear();
        }
        all.push(std::time::Instant::now());
    }
}

/// Nos testes: os ganchos só passam adiante, e a leitura para.
pub static STILL: AtomicBool = AtomicBool::new(false);

pub fn still() -> bool {
    cfg!(debug_assertions) && STILL.load(Relaxed)
}

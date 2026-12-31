//! O tempo de cada quadro do jogo, para o registro dos quadros lentos e para o `modbridge medir`. Tudo o que não é deste jogo está em
//! `mb-measure`, `mb-shim` (`frames`) e `mb-loader` (`cost`).

use std::sync::atomic::{AtomicBool, Ordering::*};

use mb_loader::{cost, cost::Cost, keys};
use mb_shim::frames::{RING, Scene};
use mb_shim::session::Session;
use mb_vr_d3d12::{fit, hooks::OWN_COSTS};

use crate::{camera, image};

pub static CAMERA: Cost = Cost::new("câmera e HUD");
pub static ARMS: Cost = Cost::new("braços e corpos dos amigos");
pub static GEAR: Cost = Cost::new("armas guardadas");
pub static MODS: Cost = Cost::new("mods e co-op");
const ALL: [&Cost; 6] = [&CAMERA, &ARMS, &GEAR, &MODS, OWN_COSTS[0], OWN_COSTS[1]];

/// Sem o mundo na frente da pessoa: menu, carregamento ou cena.
static ASIDE: AtomicBool = AtomicBool::new(true);

pub fn aside(yes: bool) {
    ASIDE.store(yes, Relaxed);
}

/// Um quadro do jogo começou. O segundo olho faz parte do mesmo.
pub fn begun() {
    #[cfg(feature = "trava-conquistas")]
    let Some(aside) = trial::begun(ASIDE.load(Relaxed)) else {
        return;
    };
    #[cfg(not(feature = "trava-conquistas"))]
    let aside = ASIDE.load(Relaxed);
    #[cfg(feature = "trava-conquistas")]
    let from = std::time::Instant::now();
    RING.frame(cost::spent(&ALL), aside);
    #[cfg(feature = "trava-conquistas")]
    trial::took(from.elapsed());
}

/// Passa a mandar os quadros ao ModBridge.
pub fn report(session: &Session) {
    cost::keep(true);
    #[cfg(feature = "trava-conquistas")]
    trial::start();
    let names = ALL.iter().map(|c| c.name().to_string());
    session.report_frames(names.collect(), look);
}

fn look() -> Scene {
    let (width, height) = fit::size().unwrap_or_default();
    let vr = match (image::is_in_vr(), camera::both()) {
        (false, _) => "não",
        (true, true) => "dois olhos",
        (true, false) => "um olho",
    };
    let [upscaler, quality, generated] = image::told();
    Scene {
        width,
        height,
        vr: vr.into(),
        upscaler,
        generated,
        quality,
        // Em VR quem joga olha para o headset: a janela do monitor pode estar atrás de outra.
        background: !image::is_in_vr() && !keys::in_front(),
    }
}

/// Só nas DLLs de prova: com `MODBRIDGE_PROVA_REGISTRO` (um arquivo), o registro fica ligado e desligado por turnos, e o arquivo
/// recebe `ligado;microssegundos;fora` de cada quadro, medidos do mesmo jeito nos dois. Um quadro varia muito mais do que o registro
/// custa, então ele também é medido por dentro: `#custo;quadros;ns por quadro;o pior;trechos cronometrados;ns de cada um`.
#[cfg(feature = "trava-conquistas")]
mod trial {
    use std::fmt::Write as _;
    use std::io::Write as _;
    use std::sync::{Mutex, OnceLock, PoisonError};
    use std::time::{Duration, Instant};

    use mb_loader::cost::{self, Cost};

    /// Do registro em si, na thread do jogo: quadros, a soma e o pior, em nanossegundos.
    static OWN: Mutex<[u64; 3]> = Mutex::new([0; 3]);
    static EMPTY: Cost = Cost::new("nada");

    pub fn took(time: Duration) {
        if TRIAL.get().is_some() {
            let ns = time.as_nanos() as u64;
            let mut own = OWN.lock().unwrap_or_else(PoisonError::into_inner);
            *own = [own[0] + 1, own[1] + ns, own[2].max(ns)];
        }
    }

    /// Quanto custa cronometrar um trecho vazio, com o registro ligado.
    fn timer() -> f64 {
        const TIMES: u32 = 100_000;
        let from = Instant::now();
        for _ in 0..TIMES {
            drop(EMPTY.start());
        }
        from.elapsed().as_nanos() as f64 / f64::from(TIMES)
    }

    const TURN: Duration = Duration::from_secs(3);
    /// Ligado, desligado, desligado, ligado: o que muda devagar na cena pesa igual nos dois.
    const ORDER: [bool; 4] = [true, false, false, true];

    struct Trial {
        began: Instant,
        last: Instant,
        on: bool,
        frames: Vec<(bool, u32, bool)>,
    }

    static TRIAL: OnceLock<Mutex<Trial>> = OnceLock::new();

    pub fn start() {
        let Some(file) = std::env::var_os("MODBRIDGE_PROVA_REGISTRO") else {
            return;
        };
        let now = Instant::now();
        let trial = TRIAL.get_or_init(|| {
            Mutex::new(Trial {
                began: now,
                last: now,
                on: true,
                frames: Vec::with_capacity(4096),
            })
        });
        std::thread::spawn(move || {
            let each = timer();
            loop {
                std::thread::sleep(Duration::from_secs(5));
                let fresh = Vec::with_capacity(4096);
                let mut now = trial.lock().unwrap_or_else(PoisonError::into_inner);
                let frames = std::mem::replace(&mut now.frames, fresh);
                drop(now);
                let mut text = String::new();
                for (on, us, aside) in frames {
                    _ = writeln!(text, "{};{us};{}", u8::from(on), u8::from(aside));
                }
                let [count, sum, worst] = *OWN.lock().unwrap_or_else(PoisonError::into_inner);
                let timed: f64 = super::ALL.iter().map(|c| c.told(1)[2]).sum();
                let mean = sum as f64 / count.max(1) as f64;
                _ = writeln!(
                    text,
                    "#custo;{count};{mean:.0};{worst};{timed:.0};{each:.0}"
                );
                // De cada trecho, em milissegundos: por quadro, no pior quadro, e quantas vezes por quadro.
                for part in super::ALL {
                    let [mean, worst, times] = part.told(count);
                    let name = part.name();
                    _ = writeln!(text, "#trecho;{name};{mean:.3};{worst:.2};{times:.1}");
                }
                let mut to = std::fs::OpenOptions::new();
                let to = to.create(true).append(true).open(&file);
                _ = to.and_then(|mut f| f.write_all(text.as_bytes()));
            }
        });
    }

    /// `None` = desligado neste quadro. Na volta, o tempo desde o último registrado não é de um quadro: vai como fora do jogo.
    pub fn begun(aside: bool) -> Option<bool> {
        let Some(trial) = TRIAL.get() else {
            return Some(aside);
        };
        let mut t = trial.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        let us = now.duration_since(t.last).as_micros() as u32;
        let was = t.on;
        t.frames.push((was, us, aside));
        t.last = now;
        let turn = now.duration_since(t.began).as_secs() / TURN.as_secs();
        t.on = ORDER[(turn % 4) as usize];
        if t.on != was {
            cost::keep(t.on);
        }
        t.on.then_some(aside || !was)
    }
}

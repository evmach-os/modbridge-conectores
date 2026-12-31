//! O HUD de cada quadro numa textura nossa, com alfa, para quem compõe os olhos. O jogo deixa de mostrá-lo.
//!
//! Quem usa: [`turn_on`]; [`named`] a cada DLSS; [`prepare`] de tempos em tempos, fora das threads do jogo; [`take`] conforme o
//! HUD deva ou não vir para cá; [`hud_of`] ou [`halves_of`] no `Present`; [`turn_off`].

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::time::Instant;

use mb_cyberpunk_hud::apart::{self, RENDER_TARGET, Surface};
use mb_vr::pairs::{Marks, Pairs, Which};
use mb_vr_d3d12::Log;
use mb_vr_d3d12::keep::{DepthCopies, Texture};

static COPIES: DepthCopies = DepthCopies::of_color();
/// Os dois olhos de um quadro, o esquerdo em cima.
static HALVES: DepthCopies = DepthCopies::of_color();
static PAIRS: Pairs = Pairs::new();
static TAKE: AtomicBool = AtomicBool::new(false);
/// O jogo desenha os dois olhos.
static BOTH: AtomicBool = AtomicBool::new(false);
/// O quadro do olho esquerdo recém-guardado.
static FIRST: AtomicU64 = AtomicU64::new(0);
static MARKS: Marks = Marks::new();

fn now() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// `both`: o HUD vem um para cada olho. Pode levar até 2 s: não chame da thread do jogo. O HUD continua no jogo até [`take`].
pub fn turn_on(both: bool) -> Result<(), String> {
    take(false);
    BOTH.store(both, SeqCst);
    apart::listen(keep)
}

pub fn turn_off(log: &Log) {
    take(false);
    log.line(apart::summary());
    if let Err(e) = apart::stop() {
        log.line(format!("superfície do HUD: {e}"));
    }
    COPIES.clear();
    HALVES.clear();
}

/// Falso em menu, mapa e carregamento, que usam a mesma superfície: o jogo os mostra.
pub fn take(ours: bool) {
    TAKE.store(ours, Release);
    if !ours {
        MARKS.forget();
        apart::set_split(false);
    }
}

/// O DLSS deste quadro acabou de ser gravado.
pub fn named(frame: usize) {
    PAIRS.named(frame);
}

pub fn prepare() -> Result<(), String> {
    COPIES
        .prepare()
        .and_then(|()| HALVES.prepare())
        .map_err(|e| e.to_string())
}

/// O HUD do quadro `frame`, em `COMMON`: `R8G8B8A8_TYPELESS`, para ler como `UNORM_SRGB`, com a cor já multiplicada pelo
/// alfa. Se só ele falta, vale o último: um quadro sem HUD pisca. `None` = o jogo o pôs na imagem, ou não há nenhum.
pub fn hud_of(frame: usize) -> Option<Texture> {
    pick(&COPIES, frame)
}

fn pick(copies: &DepthCopies, frame: usize) -> Option<Texture> {
    if !TAKE.load(Acquire) {
        return None;
    }
    let number = PAIRS.number(frame);
    let own = number.and_then(|n| copies.of(n as usize));
    match MARKS.which(number, own.is_some(), now()) {
        Which::Own => own.map(|(texture, _)| texture),
        Which::Newest => copies.latest(),
        Which::Nothing => None,
    }
}

/// Idem, com os dois olhos: o esquerdo na metade de cima.
pub fn halves_of(frame: usize) -> Option<Texture> {
    pick(&HALVES, frame)
}

/// O HUD do quadro `frame` está guardado, ou é o jogo que o mostra?
pub fn has(frame: usize) -> bool {
    let kept = |number| {
        let number = number as usize;
        HALVES.of(number).is_some() || COPIES.of(number).is_some()
    };
    !TAKE.load(Acquire) || PAIRS.number(frame).is_some_and(kept)
}

/// Na thread de desenho do jogo. Sem lugar para a cópia, o jogo mostra o HUD.
fn keep(s: &Surface) -> bool {
    // SAFETY: (todo o `match`) a lista aberta e a superfície que o jogo acabou de desenhar, no estado combinado.
    let (number, kept) = unsafe {
        match s.eye {
            0 if BOTH.load(Acquire) => {
                let number = PAIRS.hud();
                // Só com lugar pronto o jogo passa a desenhar um olho de cada vez.
                if TAKE.load(Acquire) && HALVES.expect_halves(s.resource) {
                    apart::set_split(true);
                }
                (number, false)
            }
            0 => {
                let number = PAIRS.hud();
                let kept = TAKE.load(Acquire)
                    && COPIES.copy(
                        s.commands,
                        s.resource,
                        RENDER_TARGET,
                        [0; 4],
                        number as usize,
                    );
                (number, kept)
            }
            1 => {
                let number = PAIRS.hud();
                FIRST.store(number, Relaxed);
                let half =
                    HALVES.copy_half(s.commands, s.resource, RENDER_TARGET, number as usize, 0);
                if half {
                    // Só vale com o outro olho.
                    return true;
                }
                (number, false)
            }
            _ => {
                let number = FIRST.load(Relaxed);
                let half =
                    HALVES.copy_half(s.commands, s.resource, RENDER_TARGET, number as usize, 1);
                (number, half)
            }
        }
    };
    if kept {
        MARKS.kept(now());
    } else {
        MARKS.burned(number);
    }
    kept
}

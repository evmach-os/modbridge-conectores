//! O tamanho da imagem do jogo: o do olho do headset enquanto a pessoa está no mundo em 3D, e o da pessoa no resto. As opções salvas do
//! jogo não mudam.
//!
//! Numa janela comum o motor acompanha o tamanho dela. Em tela cheia ou sem bordas ele segue desenhando no tamanho do monitor, e com a
//! proporção presa em 16:9 põe faixas em cima e embaixo do olho. Por isso [`Screen`] pede a janela comum enquanto o VR está ligado, e não a cada
//! entrada no mundo: essa troca abre o menu de pausa. Fora do mundo a janela fica no tamanho que o jogo tinha.

use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use mb_loader::filelog::FileLog;
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_vr_d3d12::config::EYE_SIZE;
use mb_vr_d3d12::{fit, screen};

/// A pessoa quer a resolução do headset (`stereo.resolution`).
pub static SHARP: AtomicBool = AtomicBool::new(true);
/// O mundo está sendo desenhado em volta da cabeça: um olho e depois o outro, ou uma imagem só para os dois.
static WORLD: AtomicBool = AtomicBool::new(false);

/// O tamanho que a imagem tinha em tela cheia, enquanto o VR usa a janela comum.
static HOME: Mutex<Option<(u32, u32)>> = Mutex::new(None);

fn home() -> Option<(u32, u32)> {
    *HOME.lock().unwrap_or_else(PoisonError::into_inner)
}

/// De quanto em quanto tempo olhar.
const STEP: Duration = Duration::from_millis(20);

/// Avisa, a cada quadro, se ele é do mundo em 3D.
pub fn world(on: bool) {
    WORLD.store(on, Relaxed);
}

/// O VR está ligado, e a pessoa quer a resolução do headset.
fn can_be_sharp() -> bool {
    crate::image::is_in_vr() && SHARP.load(Relaxed)
}

/// O mundo em 3D está sendo desenhado no tamanho do olho.
fn is_sharp() -> bool {
    WORLD.load(Relaxed) && SHARP.load(Relaxed)
}

type Get = extern "system-unwind" fn(Object) -> u32;
type Set = extern "system-unwind" fn(Object, u32);
type GetView = extern "system-unwind" fn(Object) -> Object;
type GetOf = extern "system-unwind" fn(Object, Object) -> u32;
type SetOf = extern "system-unwind" fn(Object, Object, u32);

/// `via.render.WindowMode.Normal`.
const WINDOW: u32 = 0;
/// `via.DisplayType.Fit`: a imagem ocupa a janela toda.
const FIT: u32 = 0;

/// Como o motor mostra a imagem.
pub struct Screen {
    mode: (Get, Set),
    view: GetView,
    kind: (GetOf, SetOf),
}

/// O que o jogo tinha, enquanto o nosso vale: o modo da janela e a proporção.
pub struct Theirs {
    mode: Option<u32>,
    kind: Option<u32>,
}

impl Theirs {
    pub const fn new() -> Self {
        Self {
            mode: None,
            kind: None,
        }
    }
}

impl Screen {
    pub fn find(types: &Db) -> Result<Self, String> {
        const RENDERER: &str = "via.render.Renderer";
        const VIEW: &str = "via.SceneView";
        let of = |class: &str, name: &str, takes: &[&str]| {
            types.address(class, name, takes).map(|at| at as usize)
        };
        let get_mode = of(RENDERER, "get_WindowMode", &[])?;
        let set_mode = of(RENDERER, "set_WindowMode", &["via.render.WindowMode"])?;
        let view = of("via.SceneManager", "get_MainView", &[])?;
        let get_kind = of(VIEW, "get_DisplayType", &[])?;
        let set_kind = of(VIEW, "set_DisplayType", &["via.DisplayType"])?;
        // SAFETY: o banco diz que ali estão estas funções.
        Ok(unsafe {
            Self {
                mode: (
                    std::mem::transmute::<usize, Get>(get_mode),
                    std::mem::transmute::<usize, Set>(set_mode),
                ),
                view: std::mem::transmute::<usize, GetView>(view),
                kind: (
                    std::mem::transmute::<usize, GetOf>(get_kind),
                    std::mem::transmute::<usize, SetOf>(set_kind),
                ),
            }
        })
    }

    /// A cada quadro, antes do desenho.
    pub fn step(&self, context: Object, theirs: &mut Theirs) {
        let sharp = is_sharp();
        #[cfg(debug_assertions)]
        let (fits, windowed) = self.tested(context, sharp);
        #[cfg(not(debug_assertions))]
        let (fits, windowed) = (sharp, can_be_sharp());
        // Sem imagem ainda, não há tamanho a guardar.
        let size = fit::size();
        let windowed = windowed && (size.is_some() || theirs.mode.is_some());
        if let Some(new) = kept(windowed, WINDOW, (self.mode.0)(context), &mut theirs.mode) {
            if windowed {
                fit::remember();
                let mut home = HOME.lock().unwrap_or_else(PoisonError::into_inner);
                *home = home.or(size);
            }
            (self.mode.1)(context, new);
        }
        if !windowed {
            *HOME.lock().unwrap_or_else(PoisonError::into_inner) = None;
        }
        let view = (self.view)(context);
        if view.is_null() {
            return;
        }
        if let Some(new) = kept(fits, FIT, (self.kind.0)(context, view), &mut theirs.kind) {
            (self.kind.1)(context, view, new);
        }
    }

    /// Só para os testes, do `tela.txt`: o modo da janela, quais dos dois ajustes valem (1 = a imagem inteira, 2 = a janela)
    /// e a vez: o modo é posto quando ela muda.
    #[cfg(debug_assertions)]
    fn tested(&self, context: Object, sharp: bool) -> (bool, bool) {
        use std::sync::atomic::AtomicU32;
        static FRAMES: AtomicU32 = AtomicU32::new(0);
        static PARTS: AtomicU32 = AtomicU32::new(3);
        static PUT: AtomicU32 = AtomicU32::new(u32::MAX);
        if FRAMES.fetch_add(1, Relaxed).is_multiple_of(60) {
            let said = crate::carry::written("tela.txt");
            let n: Vec<u32> = said
                .split_whitespace()
                .filter_map(|w| w.parse().ok())
                .collect();
            if let [mode, parts, turn] = n[..] {
                PARTS.store(parts, Relaxed);
                if PUT.swap(turn, Relaxed) != turn {
                    (self.mode.1)(context, mode);
                }
            }
            let view = (self.view)(context);
            let kind = (!view.is_null()).then(|| (self.kind.0)(context, view));
            crate::carry::note(format!(
                "tela: modo {}, proporção {kind:?}, janela {:?}, no mundo {sharp}",
                (self.mode.0)(context),
                fit::size()
            ));
        }
        let parts = PARTS.load(Relaxed);
        (sharp && parts & 1 != 0, can_be_sharp() && parts & 2 != 0)
    }
}

/// `ours` enquanto `needed`, e depois o que era. Devolve o que gravar no motor, se algo muda. `theirs`: o do jogo, enquanto o nosso vale.
pub fn kept(needed: bool, ours: u32, now: u32, theirs: &mut Option<u32>) -> Option<u32> {
    if !needed {
        return theirs.take().filter(|t| *t != now);
    }
    // Também quando a pessoa mexe no menu com o nosso ligado: é para isto que vai voltar.
    (now != ours).then(|| {
        *theirs = Some(now);
        ours
    })
}

/// Quem mexe na janela não pode ser a thread do desenho, que ela espera.
pub fn start(log: &FileLog) -> Result<(), String> {
    let log = log.clone();
    let work = move || {
        let (mut now, mut said) = (None, String::new());
        loop {
            std::thread::sleep(STEP);
            let eye = || screen::headset_eye().unwrap_or(EYE_SIZE.into());
            let wanted = is_sharp().then(eye).or_else(home);
            // Com o nosso valendo, olha sempre: o motor também mexe na janela, ao trocar o modo dela.
            if wanted == now && wanted.is_none_or(|w| fit::size().is_none_or(|s| s == w)) {
                continue;
            }
            now = wanted;
            let begun = Instant::now();
            let done = wanted.map_or_else(fit::give_back, fit::fit);
            let took = begun.elapsed().as_millis();
            let what = match (done, wanted) {
                (Err(e), _) => format!("tamanho da imagem: {e}"),
                (_, Some((w, h))) if wanted == home() => format!("a imagem em {w}x{h}"),
                (_, Some((w, h))) => format!("cada olho em {w}x{h}"),
                (_, None) => "a imagem voltou ao tamanho do jogo".into(),
            };
            if what != said {
                log.line(format!("{what}, em {took} ms"));
                said = what;
            }
        }
    };
    let thread = std::thread::Builder::new().name("modbridge-tamanho".into());
    thread.spawn(work).map(drop).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_game_had_comes_back() {
        let mut theirs = None;
        assert_eq!(kept(false, 0, 2, &mut theirs), None);
        assert_eq!(kept(true, 0, 2, &mut theirs), Some(0));
        assert_eq!(kept(true, 0, 0, &mut theirs), None);
        // A pessoa escolheu outro no menu.
        assert_eq!(kept(true, 0, 1, &mut theirs), Some(0));
        assert_eq!(kept(false, 0, 0, &mut theirs), Some(1));
        assert_eq!(kept(false, 0, 1, &mut theirs), None);
        // Já era o nosso: não há o que devolver.
        assert_eq!(kept(true, 0, 0, &mut theirs), None);
        assert_eq!(kept(false, 0, 0, &mut theirs), None);
    }
}

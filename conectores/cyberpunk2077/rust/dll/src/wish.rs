//! A geração de quadros e o DLSS escolhidos no `vr.toml`, sem passar pelo menu do jogo.
//!
//! O modo do DLSS decide o tamanho em que o jogo desenha, e só o jogo o muda. Quem amplia é o DLSS do ModBridge
//! ([`crate::own_dlss`]) ou o do jogo. A opção do jogador fica como está.

use std::sync::Once;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::time::{Duration, Instant};

use mb_cyberpunk_call::{Arg, Inside, every_frame, turn_on};
use mb_vr_d3d12::Log;
use mb_vr_d3d12::config::{Dlss, MonitorConfig, VrConfig};

const EVERY: Duration = Duration::from_millis(500);

static FRAMES: AtomicBool = AtomicBool::new(false);
/// De quem é o DLSS: no headset e no monitor.
static OWN: [AtomicBool; 2] = [AtomicBool::new(true), AtomicBool::new(false)];
/// O lugar em [`Dlss::ALL`], mais 1. 0 = o do menu do jogo.
static MODE: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
/// A nitidez depois do nosso, nos bits de um `f32`. O jogo tem a dele no menu: sem escolha, não pomos outra.
static SHARP: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
static IN_VR: AtomicBool = AtomicBool::new(false);
/// Só para testes: 0 = o arquivo decide.
static FORCED: AtomicU32 = AtomicU32::new(0);

fn place(dlss: Option<Dlss>) -> u32 {
    let at = |d| Dlss::ALL.iter().position(|o| *o == d).unwrap_or(0) as u32 + 1;
    dlss.map_or(0, at)
}

/// O que o arquivo pede para o VR.
pub fn configure(config: &VrConfig) {
    FRAMES.store(config.frames.is_ours(), Release);
    OWN[0].store(config.own_dlss, Release);
    MODE[0].store(place(config.dlss), Release);
    SHARP[0].store(config.sharpness.to_bits(), Release);
}

/// E para o monitor, sem VR. `None` = tudo como o jogo faz.
pub fn on_monitor(config: Option<&MonitorConfig>, log: &Log) {
    let config = config.copied().unwrap_or_default();
    OWN[1].store(config.own_dlss, Release);
    MODE[1].store(place(config.dlss), Release);
    SHARP[1].store(config.sharpness.unwrap_or(0.0).to_bits(), Release);
    if config.own_dlss || config.dlss.is_some() {
        follow(log);
    }
}

/// Só atômicos.
pub fn more_frames() -> bool {
    match FORCED.load(Acquire) {
        0 => FRAMES.load(Acquire),
        forced => forced == 2,
    }
}

/// Liga ou desliga sem mexer no arquivo. `None` = ele decide.
#[cfg(debug_assertions)]
pub fn force(on: Option<bool>) {
    FORCED.store(on.map_or(0, |on| 1 + u32::from(on)), Release);
}

/// De quem é o DLSS, sem mexer no arquivo.
#[cfg(debug_assertions)]
pub fn own(on: bool) {
    OWN[0].store(on, Release);
}

/// O VR ligou ou desligou.
pub fn in_vr(on: bool, log: &Log) {
    IN_VR.store(on, SeqCst);
    if on {
        follow(log);
    }
}

/// Passa a aplicar as escolhas, até o jogo fechar.
fn follow(log: &Log) {
    static ONCE: Once = Once::new();
    if let Err(e) = turn_on() {
        return log.line(format!("o DLSS fica como está no jogo: {e}"));
    }
    let log = Log::clone(log);
    ONCE.call_once(move || {
        let mut switch = Switch::default();
        let mut last: Option<Instant> = None;
        let mut own_failed = false;
        every_frame(move |inside| {
            if last.is_some_and(|l| l.elapsed() < EVERY) {
                return;
            }
            last = Some(Instant::now());
            let here = usize::from(!IN_VR.load(Acquire));
            mb_dlss::service::sharpen(f32::from_bits(SHARP[here].load(Acquire)));
            if let Err(e) = crate::own_dlss::turn(OWN[here].load(Acquire), &log)
                && !std::mem::replace(&mut own_failed, true)
            {
                log.line(format!("DLSS do mod: vale o do jogo: {e}"));
            }
            match switch.go(MODE[here].load(Acquire), &mut Running(inside)) {
                None => {}
                Some(Ok(text)) => log.line(format!("DLSS: {text}")),
                Some(Err(e)) => log.line(format!("DLSS: continua como estava: {e}")),
            }
        });
    });
}

/// O que se pede ao jogo.
trait Game {
    /// Quem amplia a imagem, como no menu: `DLSS`, `FSR2`, `Off`...
    fn upscaler(&mut self) -> Result<String, String>;
    /// O modo, no número do jogo. `None` = o do jogador.
    fn ask(&mut self, mode: Option<u32>) -> Result<(), String>;
}

#[derive(Default)]
struct Switch {
    applied: u32,
    /// O pedido que já falhou: o erro é dito uma vez, e a tentativa continua.
    failed: u32,
}

impl Switch {
    fn go(&mut self, mode: u32, game: &mut impl Game) -> Option<Result<&'static str, String>> {
        if mode == self.applied {
            return None;
        }
        match Self::apply(mode, game) {
            Ok(name) => {
                (self.applied, self.failed) = (mode, 0);
                Some(Ok(name))
            }
            Err(e) => (std::mem::replace(&mut self.failed, mode) != mode).then_some(Err(e)),
        }
    }

    fn apply(mode: u32, game: &mut impl Game) -> Result<&'static str, String> {
        // A lista do jogo começa em "Auto" e segue na ordem de [`Dlss::ALL`].
        let Some(dlss) = (mode as usize).checked_sub(1).map(|i| Dlss::ALL[i]) else {
            game.ask(None)?;
            return Ok("o do jogo");
        };
        let now = game.upscaler()?;
        if now != "DLSS" {
            // TODO(fase-11, cyberpunk): ligar o DLSS também quando o menu do jogo está em outro ampliador ou desligado.
            return Err(format!(
                "o jogo está com {now} em \"Escala de resolução\"; escolha DLSS lá uma vez"
            ));
        }
        game.ask(Some(mode))?;
        Ok(dlss.name())
    }
}

struct Running<'a>(&'a Inside);

impl Game for Running<'_> {
    fn upscaler(&mut self) -> Result<String, String> {
        const MISSING: &str = "sem as opções do jogo";
        let inside = self.0;
        let settings = inside.call_static("ScriptGameInstance", "GetSettingsSystem", &[])?;
        // O valor segura o objeto vivo enquanto ele é usado.
        let settings = settings.value()?;
        let settings = settings.object().ok_or(MISSING)?;
        let path = [
            Arg::Text("/graphics/presets"),
            Arg::Text("ResolutionScaling"),
        ];
        let option = inside.call(settings, "GetVar", &path)?.value()?;
        let value = inside.call(option.object().ok_or(MISSING)?, "GetValue", &[])?;
        Ok(value.value()?.text().ok_or(MISSING)?)
    }

    fn ask(&mut self, mode: Option<u32>) -> Result<(), String> {
        // O tamanho primeiro: o jogo pergunta por ele ao aplicar o modo.
        mb_framegen::scale::honor(mode.is_some())?;
        mb_cyberpunk_stereo::resolution::ask_dlss(mode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        upscaler: &'static str,
        ready: bool,
        asked: Vec<Option<u32>>,
    }

    impl Game for Fake {
        fn upscaler(&mut self) -> Result<String, String> {
            Ok(self.upscaler.into())
        }
        fn ask(&mut self, mode: Option<u32>) -> Result<(), String> {
            if !self.ready {
                return Err("ainda não".into());
            }
            self.asked.push(mode);
            Ok(())
        }
    }

    fn game(upscaler: &'static str) -> Fake {
        Fake {
            upscaler,
            ready: true,
            asked: Vec::new(),
        }
    }

    #[test]
    fn the_mode_changes_and_the_players_own_comes_back() {
        let (mut s, mut g) = (Switch::default(), game("DLSS"));
        assert!(s.go(0, &mut g).is_none());
        assert_eq!(s.go(2, &mut g), Some(Ok("quality")));
        assert!(s.go(2, &mut g).is_none());
        assert_eq!(s.go(5, &mut g), Some(Ok("ultra")));
        assert_eq!(s.go(0, &mut g), Some(Ok("o do jogo")));
        assert_eq!(g.asked, [Some(2), Some(5), None]);
    }

    #[test]
    fn it_tries_again_and_complains_once() {
        let (mut s, mut g) = (Switch::default(), game("DLSS"));
        g.ready = false;
        assert!(s.go(2, &mut g).unwrap().is_err());
        assert!(s.go(2, &mut g).is_none());
        g.ready = true;
        assert_eq!(s.go(2, &mut g), Some(Ok("quality")));
    }

    #[test]
    fn another_upscaler_is_left_alone() {
        let (mut s, mut g) = (Switch::default(), game("FSR2"));
        assert!(s.go(2, &mut g).unwrap().unwrap_err().contains("FSR2"));
        assert!(g.asked.is_empty());
    }
}

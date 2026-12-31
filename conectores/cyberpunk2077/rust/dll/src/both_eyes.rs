//! O modo de 3D "full": o jogo desenha os dois olhos (`mb-cyberpunk-stereo`), e cada um vai para o seu lado. Quando e com que lentes
//! é do [`TwoEyes`].

use std::path::Path;
use std::time::Instant;

use mb_cyberpunk_hud as hud;
use mb_cyberpunk_stereo as stereo;
use mb_loader::filelog::FileLog;
use mb_vr::math::Pose;
use mb_vr_d3d12::Log;
use mb_vr_d3d12::config::{EYE_SIZE, StereoMode, VrConfig};
use mb_vr_d3d12::stereo::Shot;
use mb_vr_d3d12::two_eyes::{self, Lenses, TwoEyes};

use crate::eye_history;

static EYES: TwoEyes = TwoEyes::new();

/// Deixa os dois olhos prontos para F8 + V. Só vale na abertura do jogo, então roda mesmo com o VR desligado; quem não
/// quer escreve `mode = "mono"` no `vr.toml`.
pub fn prepare(log: &FileLog, config: &Path) {
    #[cfg(debug_assertions)]
    if let Err(e) = mb_vr_d3d12::lost::keep_details() {
        log.line(format!("sem os detalhes de uma perda da placa: {e}"));
    }
    let text = std::fs::read_to_string(config).unwrap_or_default();
    let config = VrConfig::parse(&text).ok().map(|(c, _)| c);
    if config.as_ref().is_some_and(refused) {
        return;
    }
    if config.is_some_and(|c| c.opens_sharp()) {
        let [width, height] = EYE_SIZE;
        log.line(match stereo::resolution::ask(width * 2, height) {
            Ok(()) => format!("imagem: {width} x {height} por olho"),
            Err(e) => format!("imagem do tamanho do monitor: {e}"),
        });
    }
    let start = Instant::now();
    log.line(match stereo::prepare() {
        Ok(()) => format!(
            "dois olhos: preparado em {} ms",
            start.elapsed().as_millis()
        ),
        Err(e) => format!(
            "dois olhos indisponíveis ({} ms): {e}",
            start.elapsed().as_millis()
        ),
    });
}

fn refused(config: &VrConfig) -> bool {
    config.stereo.mode == Some(StereoMode::Mono)
}

/// Liga ou desliga no jogo. Roda na thread de controle.
pub fn switch(mode: StereoMode, log: &Log) -> bool {
    match mode {
        StereoMode::Full => EYES
            .turn_on(&Game, log)
            .map_err(|e| log.line(format!("dois olhos: {e}")))
            .is_ok(),
        StereoMode::Mono => {
            EYES.turn_off(&Game, log);
            true
        }
        StereoMode::Depth => false,
    }
}

/// Roda no `Present`: sem espera.
pub fn shot() -> Option<Shot> {
    EYES.shot(&Game)
}

struct Game;

impl two_eyes::Game for Game {
    fn turn_on(&self, eyes: &stereo::Eyes, lenses: &Lenses, log: &Log) -> Result<(), String> {
        stereo::turn_on(eyes)?;
        // Sem isto a imagem continua certa, só o HUD fica duplicado.
        if let Err(e) = hud::turn_on(eyes) {
            log.line(e);
        }
        eye_history::set(Some(lenses));
        Ok(())
    }

    fn set_eyes(&self, eyes: &stereo::Eyes, lenses: &Lenses) {
        stereo::set_eyes(eyes);
        hud::set_eyes(eyes);
        eye_history::set(Some(lenses));
    }

    fn turn_off(&self, log: &Log) {
        eye_history::set(None);
        log.line(hud::summary());
        if let Err(e) = hud::turn_off() {
            log.line(e);
        }
        log.line(stereo::resolution::summary());
        log.line(stereo::summary());
        if let Err(e) = stereo::turn_off() {
            log.line(format!("dois olhos: {e}"));
        }
    }

    fn pause(&self, on: bool) {
        stereo::pause(on);
    }

    fn loading(&self) -> bool {
        crate::menu::on_loading_screen()
    }

    fn drawing(&self) -> bool {
        stereo::drawing_both()
    }

    fn head(&self) -> Option<Pose> {
        crate::image_head()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn so_mono_escrito_recusa_os_dois_olhos() {
        let refused = |text: &str| refused(&VrConfig::parse(text).unwrap().0);
        assert!(!refused(""));
        assert!(!refused("enabled = true\n"));
        assert!(!refused("[stereo]\nmode = \"full\"\n"));
        assert!(!refused("[stereo]\n# mode = \"mono\"\n"));
        assert!(refused("[stereo]\nmode = \"mono\"\n"));
    }
}

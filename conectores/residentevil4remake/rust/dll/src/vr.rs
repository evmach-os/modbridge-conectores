//! O VR do jogo, pelo `mb-vr-d3d12`. Desligado até a pessoa pedir, pelo `vr.toml` ou pelos atalhos.

use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use mb_loader::filelog::FileLog;
use mb_vr_d3d12::config::StereoMode;
use mb_vr_d3d12::{Active, Command, Log, Options, Vr};

use crate::{camera, image, size};

static VR: OnceLock<Vr> = OnceLock::new();

/// Um runtime de verdade aberto junto com o jogo pode derrubá-lo.
const OPENING: Duration = Duration::from_secs(20);

/// As escolhas da tela Jogar são as mesmas do menu dentro do jogo.
const MANIFEST: &str = include_str!("../../../manifest.json");

/// A pessoa acabou de entrar no mundo: a vista se centraliza nela.
pub fn settle() {
    if let Some(vr) = VR.get() {
        vr.command(Command::Settle);
    }
}

/// Passa a escutar o `vr.toml` e os atalhos até o jogo fechar. As chaves estão no README do `mb-vr-d3d12`.
pub fn start(dir: &Path, log: &FileLog) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("não criei {}: {e}", dir.display()))?;
    let exe = std::env::current_exe().unwrap_or_default();
    image::start(exe.parent().unwrap_or(dir), dir, log)?;
    let to = log.clone();
    let vr_log = Log::new(move |line| to.line(format!("VR: {line}")));
    crate::places::set_file(dir.join("lugares.txt"));
    let mut options = Options::new("Resident Evil 4", dir.join("vr.toml"), vr_log);
    options.sounds = cfg!(not(debug_assertions));
    let begun = Instant::now();
    options.ready = Arc::new(move || begun.elapsed() > OPENING);
    options.on_change = Arc::new(|active| {
        camera::follow(active == Active::Vr);
        image::in_vr(active == Active::Vr);
    });
    options.image_head = Arc::new(camera::image_head);
    options.image_shot = Arc::new(image::shot);
    options.image_depth = Arc::new(image::depth);
    options.more_frames = Arc::new(image::more_frames);
    options.dlss = true;
    options.latency = true;
    options.mods = |known| mb_menu::settings::of_manifest(MANIFEST, known);
    options.room = true;
    options.image_overlay = Arc::new(crate::hud::overlay);
    options.on_stereo = Arc::new(camera::stereo);
    options.on_comfort = Arc::new(crate::acts::comfort);
    options.on_config = Arc::new(|c| {
        size::SHARP.store(c.stereo.sharp, Relaxed);
        image::configure(c);
    });
    options.on_monitor = Arc::new(image::on_monitor);
    options.image_spot = Arc::new(crate::laser::of_image);
    options.laser = true;
    options.body_items = Some(true);
    options.default_stereo = StereoMode::Full;
    options.depth_mode = false;
    let vr = mb_vr_d3d12::start(options).map_err(|e| format!("não criei a thread: {e}"))?;
    // Fica até o jogo fechar: soltar desligaria.
    let _ = VR.set(vr);
    Ok(())
}

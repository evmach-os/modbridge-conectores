//! # modbridge_cyberpunk.dll
//!
//! A parte do ModBridge que roda dentro do Cyberpunk 2077, carregada pela proxy (`mb-proxy`).
//!
//! Confere em que executável e versão está e liga duas partes, uma sem depender da outra:
//!
//! - a leitura do jogo (`mb-cyberpunk-rtti`), que não escreve nada nele;
//! - o VR (`mb-vr-d3d12`), pelos atalhos F8 + T e F8 + V ou pelo `vr.toml`. Até lá não há gancho nem OpenXR. Com a imagem no
//!   headset, a geração de quadros fica desligada (`mb-framegen`).
//!
//! Numa versão desconhecida, ou em outro programa, só escreve o motivo no `modbridge.log`.

#![cfg(windows)]

mod begin;
mod both_eyes;
mod buffers;
#[cfg(debug_assertions)]
mod console;
#[cfg(debug_assertions)]
mod crash;
mod depth_eye;
#[cfg(debug_assertions)]
mod enter;
mod eye_history;
#[allow(dead_code, reason = "entra quando o modo \"depth\" compuser o HUD")]
mod hud_layer;
mod menu;
mod notice;
mod own_dlss;
mod own_latency;
mod pairing;
mod save;
mod scope;
#[cfg(debug_assertions)]
mod test_saves;
mod vr_api;
mod wish;

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use mb_cyberpunk_rtti::session;
use mb_loader::filelog::FileLog;
use mb_loader::pe::Version;
use mb_vr::math::Pose;
use mb_vr_d3d12::config::{Latency, MonitorFrames, StereoMode};
use mb_vr_d3d12::{Active, Log, Options};
use windows_sys::Win32::System::LibraryLoader::{
    FindResourceW, GetModuleFileNameW, LoadResource, LockResource, SizeofResource,
};

static VR: OnceLock<mb_vr_d3d12::Vr> = OnceLock::new();

const EXECUTABLE: &str = "Cyberpunk2077.exe";

/// Versões conferidas: `(versão do arquivo, nome)`. O texto "3.0.5832351" que o Windows mostra é a mesma versão:
/// 88 × 65536 + 65183 = 5832351.
const KNOWN_VERSIONS: &[([u16; 4], &str)] = &[([3, 0, 88, 65183], "2.51")];

/// Resultado para a proxy.
const ON: u32 = 0;
const OFF: u32 = 1;
const PANICKED: u32 = 2;

/// Chamada uma vez pela proxy, numa thread própria e fora da trava do carregador.
#[unsafe(no_mangle)]
pub extern "system" fn modbridge_start() -> u32 {
    std::panic::catch_unwind(start).unwrap_or(PANICKED)
}

fn start() -> u32 {
    let Some(exe) = executable() else { return OFF };
    let log = FileLog::open(exe.parent().unwrap_or(Path::new(".")), "cyberpunk").in_background();
    // Antes de tudo, e em qualquer versão do jogo.
    #[cfg(debug_assertions)]
    test_saves::confine(&log, exe.parent().unwrap_or(Path::new(".")));
    match check(&exe, executable_version().as_ref()) {
        Ok(name) => {
            log.line(format!("Cyberpunk 2077 {name}: versão conhecida"));
            let Some(dir) = data_dir(&exe) else {
                log.line("desligado: sem a pasta de dados");
                return OFF;
            };
            #[cfg(feature = "trava-conquistas")]
            {
                let log = log.clone();
                mb_steam::no_prizes::start(move |text| log.line(text));
            }
            #[cfg(debug_assertions)]
            {
                crash::watch(&log);
            }
            // Antes de tudo: só vale se for antes de o jogo criar o vídeo.
            both_eyes::prepare(&log, &dir.join("vr.toml"));
            let reading = read_game(&log, &dir);
            let vr = start_vr(&log, &dir);
            #[cfg(debug_assertions)]
            {
                console::keep_saves_safe(&log);
                console::start(&log, &dir);
            }
            if reading || vr { ON } else { OFF }
        }
        Err(reason) => {
            log.line(format!("desligado: {reason}"));
            OFF
        }
    }
}

/// Onde ficam a configuração e os logs. Sem a pasta escrita ao lado da DLL (instalado antes dela), vale a de costume.
fn data_dir(exe: &Path) -> Option<PathBuf> {
    let home = mb_loader::home::find(exe.parent()?)
        .ok()
        .or_else(|| Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("ModBridge")))?;
    let dir = home.join("cyberpunk");
    let _ = std::fs::create_dir_all(&dir);
    Some(dir)
}

/// Passa a escutar os atalhos e o `vr.toml` até o jogo fechar. As chaves estão no README do `mb-vr-d3d12`.
fn start_vr(log: &FileLog, dir: &Path) -> bool {
    let vr_log = log.clone();
    let vr_log = Log::new(move |line| vr_log.line(format!("VR: {line}")));
    let mut options = Options::new("Cyberpunk 2077", dir.join("vr.toml"), vr_log.clone());
    own_dlss::configure(dir, &vr_log);
    let line = vr_log.clone();
    let framegen = mb_framegen::Follower::start(move |text| line.line(text))
        .map_err(|e| log.line(format!("geração de quadros: não criei a thread: {e}")))
        .ok()
        .map(Arc::new);
    let monitor_framegen = framegen.clone();
    options.on_change = Arc::new(move |active| {
        // Os quadros gerados pelo jogo não chegam ao headset, e deixam os de verdade mais lentos.
        if let Some(f) = &framegen {
            f.set(active != Active::Off);
        }
        wish::in_vr(active == Active::Vr, &vr_log);
        let done = if active == Active::Vr {
            if let Err(e) = mb_framegen::watch_cameras() {
                vr_log.line(format!("a pose de cada imagem será estimada: {e}"));
            }
            if let Err(e) = mb_framegen::reflex::watch() {
                vr_log.line(format!("o jogo não segue o ritmo dos quadros gerados: {e}"));
            }
            mb_framegen::reflex::also_wait(Some(|| mb_vr_d3d12::pace::PACE.wait()));
            own_latency::in_vr(true);
            if let Err(e) = mb_cyberpunk_stereo::effects::hide() {
                vr_log.line(format!("efeitos de tela continuam ligados: {e}"));
            }
            mb_cyberpunk_camera::set_riding(mb_cyberpunk_hands::looking_from_vehicle);
            mb_cyberpunk_camera::turn_on().map(|()| "a câmera segue a cabeça")
        } else {
            mb_cyberpunk_stereo::effects::restore();
            mb_framegen::reflex::also_wait(None);
            own_latency::in_vr(false);
            vr_log.line(mb_latency::service::summary());
            mb_framegen::stop_watching_cameras();
            vr_log.line(mb_cyberpunk_camera::summary());
            mb_cyberpunk_camera::turn_off().map(|()| "a câmera é a do jogo")
        };
        match done {
            Ok(text) => vr_log.line(text),
            Err(e) => vr_log.line(format!("câmera: {e}")),
        }
        // Na tela grande eles são só um controle: sem a câmera na cabeça, nenhum movimento vale.
        let hands = if active != Active::Off {
            mb_cyberpunk_hands::turn_on().map(|()| "os controles do headset jogam")
        } else {
            vr_log.line(mb_cyberpunk_hands::summary());
            mb_cyberpunk_hands::turn_off().map(|()| "os controles do headset estão desligados")
        };
        match hands {
            Ok(text) => vr_log.line(text),
            Err(e) => vr_log.line(format!("controles: {e}")),
        }
        let reach = if active == Active::Vr {
            mb_cyberpunk_reach::world::turn_on(mb_cyberpunk_reach::world::Buttons {
                claim: mb_cyberpunk_hands::claim,
                claim_triggers: mb_cyberpunk_hands::claim_triggers,
                use_now: mb_cyberpunk_hands::use_now,
                press_use: mb_cyberpunk_hands::press_use,
                driving: mb_cyberpunk_hands::driving,
                choose: mb_cyberpunk_hands::choose,
                touching: mb_cyberpunk_touch::touching,
            })
            .map(|()| "as mãos usam as coisas do mundo")
        } else {
            vr_log.line(mb_cyberpunk_reach::world::summary());
            mb_cyberpunk_reach::world::turn_off()
                .map(|()| "as mãos não usam mais as coisas do mundo")
        };
        match reach {
            Ok(text) => vr_log.line(text),
            Err(e) => vr_log.line(format!("mãos no mundo: {e}")),
        }
        if active == Active::Vr {
            mb_cyberpunk_hands::set_near(near_hands);
            mb_cyberpunk_touch::set_index(|| {
                mb_cyberpunk_hands::index_tips()
                    .map(|tip| tip.map(|(at, straight)| mb_cyberpunk_touch::Index { at, straight }))
            });
            match mb_cyberpunk_touch::world::turn_on() {
                Ok(()) => vr_log.line("os dedos tocam as telas do mundo"),
                Err(e) => vr_log.line(format!("dedo nas telas: {e}")),
            }
        } else {
            vr_log.line(mb_cyberpunk_touch::world::summary());
            mb_cyberpunk_touch::world::turn_off();
        }
    });
    options.ground = Arc::new(ground);
    let line = Log::clone(&options.log);
    options.on_config = Arc::new(move |config| {
        own_latency::configure(config.latency);
        begin::configure(config, &line);
    });
    let line = Log::clone(&options.log);
    options.on_monitor = Arc::new(move |config| {
        if config.is_some()
            && let Err(e) = mb_framegen::reflex::watch()
        {
            line.line(format!("sem VR: o Reflex do jogo não foi achado: {e}"));
        }
        let frames = config.is_some_and(|c| c.frames != MonitorFrames::Game);
        // Dois geradores no mesmo jogo só atrapalham um ao outro.
        if let Some(f) = &monitor_framegen {
            f.set(frames);
        }
        wish::on_monitor(config, &line);
        if let Err(e) = monitor_frames(frames, &line) {
            line.line(format!("sem VR: sem quadros gerados: {e}"));
        }
        own_latency::on_monitor(config.map_or(Latency::Game, |c| c.latency));
    });
    options.in_world = Arc::new(begin::in_world);
    options.ready = Arc::new(begin::ready);
    // Desligado até a prova de que nada disto vai para o save.
    options.body_items = Some(false);
    mb_cyberpunk_hands::places::set_file(dir.join("lugares.txt"));
    options.on_comfort = Arc::new(|c| {
        mb_cyberpunk_hands::act::set_turn_step(c.turn_step);
        mb_cyberpunk_hands::act::set_walk_by_hand(c.walk == mb_vr_d3d12::Walk::Hand);
        mb_cyberpunk_hands::act::set_keep_weapon(c.hold_weapon == mb_vr_d3d12::HoldWeapon::Keep);
        mb_cyberpunk_hands::act::set_manual_reload(c.reload == mb_vr_d3d12::Reload::Manual);
        mb_cyberpunk_hands::stowed::set_on(c.body_items == Some(true));
        mb_cyberpunk_touch::set_finger_ahead(c.finger_ahead);
        mb_cyberpunk_hands::act::set_fit(mb_cyberpunk_hands::body::Fit {
            height: c.body_height * if c.seated { 0.85 } else { 1.0 },
            width: c.body_width,
            left_handed: c.weapon_hand == mb_vr::Eye::Left,
            can_drop: c.drop_weapon,
        });
    });
    options.image_head = Arc::new(image_head);
    options.image_read = Arc::new(|| {
        let camera = mb_framegen::presenting_camera()?;
        mb_cyberpunk_camera::read_of(camera.forward, camera.up)
    });
    let line = Log::clone(&options.log);
    options.default_stereo = StereoMode::Full;
    options.on_stereo = Arc::new(move |mode| switch_stereo(mode, &line));
    options.image_shot = Arc::new(|| {
        if buffers::on_monitor() {
            return buffers::monitor_shot();
        }
        let both = both_eyes::shot();
        if both.is_some() {
            depth_eye::other_mode();
        }
        both.or_else(depth_eye::shot)
    });
    options.image_depth = Arc::new(|| {
        if depth_eye::showing() {
            depth_eye::image_depth()
        } else {
            // Nos dois olhos ela só serve para os quadros entre os do jogo.
            buffers::more_frames().then(buffers::image_depth)?
        }
    });
    options.more_frames = Arc::new(buffers::more_frames);
    options.dlss = true;
    options.latency = true;
    options.game_latency = true;
    // O manifesto deste jogo não tem escolhas só dele.
    options.room = true;
    mb_menu::link::serve();
    let line = Log::clone(&options.log);
    options.notice = Arc::new(move |text| notice::show(text, &line));
    if let Err(e) = depth_eye::start_body(Log::clone(&options.log)) {
        options
            .log
            .line(format!("sem as armas no painel da palma: {e}"));
    }
    options.image_overlay = Arc::new(|| {
        if buffers::on_monitor() {
            return buffers::monitor_hud();
        }
        depth_eye::image_overlay()
    });
    options.image_whole = Arc::new(pairing::whole);
    options.image_scope = Arc::new(scope::of_image);
    match mb_vr_d3d12::start(options) {
        // Fica até o jogo fechar: soltar desligaria.
        Ok(vr) => VR.set(vr).is_ok(),
        Err(e) => {
            log.line(format!("VR desligado: não criei a thread: {e}"));
            false
        }
    }
}

/// A câmera do jogo sem a cabeça.
fn ground() -> Option<Pose> {
    let view = mb_vr::hands::WORLD.read()?;
    let axes = mb_cyberpunk_camera::view::axes();
    let head = mb_vr::head::follow(view.aim, view.head, &axes);
    Some(Pose::new(view.camera.position - head.offset, view.aim))
}

/// Troca o modo de 3D no jogo. Roda na thread de controle.
///
/// O novo liga antes de o antigo sair: cada imagem diz de que modo é, e assim nunca falta uma com 3D.
fn switch_stereo(mode: StereoMode, log: &Log) -> bool {
    if mode != StereoMode::Depth {
        // O HUD dos dois olhos e o de um só não convivem.
        depth_eye::hud_off(log);
        let done = both_eyes::switch(mode, log);
        depth_eye::turn_off(log);
        buffers::turn_off();
        if mode == StereoMode::Full && done {
            match buffers::turn_on(false, log) {
                Ok(()) => depth_eye::both_hud_on(log),
                Err(e) => log.line(format!("sem quadros intermediários: {e}")),
            }
        }
        return done;
    }
    match depth_eye::turn_on(log) {
        Ok(()) => {
            both_eyes::switch(StereoMode::Mono, log);
            depth_eye::hud_on(log);
            true
        }
        Err(e) => {
            log.line(format!("um olho e profundidade: {e}"));
            depth_eye::turn_off(log);
            false
        }
    }
}

/// O que os quadros gerados no monitor precisam do jogo: a câmera, a profundidade e o movimento. Repetir não faz mal.
fn monitor_frames(on: bool, log: &Log) -> Result<(), String> {
    if on == buffers::on_monitor() {
        return Ok(());
    }
    buffers::set_on_monitor(on);
    if !on {
        buffers::turn_off();
        hud_layer::turn_off(log);
        menu::stop();
        mb_framegen::stop_watching_cameras();
        return Ok(());
    }
    mb_framegen::watch_cameras()?;
    buffers::turn_on(false, log)?;
    // Sem saber se há menu, ou sem o HUD à parte, ele fica na imagem: os quadros gerados ainda servem.
    if let Err(e) = menu::watch().and_then(|()| hud_layer::turn_on(false)) {
        log.line(format!("sem VR: o HUD fica na imagem: {e}"));
    }
    Ok(())
}

/// Com que olhar foi feita a imagem que o jogo está mostrando.
fn image_head() -> Option<Pose> {
    let camera = mb_framegen::presenting_camera()?;
    mb_cyberpunk_camera::head_of(camera.forward, camera.up)
}

/// Liga a leitura, que vive até o jogo fechar. O que ela encontra vai para o `modbridge-cyberpunk.log`.
fn read_game(log: &FileLog, dir: &Path) -> bool {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_micros());
    let options = session::Options {
        instance_id: format!("cyberpunk-{}-{now}", std::process::id()),
        shim_version: env!("CARGO_PKG_VERSION").into(),
        config_path: Some(dir.join("modbridge.toml")).filter(|p| p.is_file()),
        log_path: Some(dir.join("modbridge-cyberpunk.log")),
        address: None,
        vr: Some(Arc::new(vr_api::Source)),
        actions: Some({
            let all = actions(log, dir);
            #[cfg(debug_assertions)]
            let _ = console::ACTIONS.set(all.clone());
            all
        }),
        dump_dir: cfg!(debug_assertions).then(|| dir.to_path_buf()),
    };
    match session::start(options) {
        Ok(session) => {
            std::mem::forget(session); // soltar pararia a leitura; o Windows encerra a thread com o jogo
            log.line(format!("leitura ligada; detalhes em {}", dir.display()));
            true
        }
        Err(reason) => {
            log.line(format!("leitura desligada: {reason}"));
            false
        }
    }
}

/// As ações dos scripts; com o `coop.toml` ligado, também o co-op.
fn actions(log: &FileLog, dir: &Path) -> Arc<dyn session::ActionSource> {
    use mb_cyberpunk_act::{Actions, Scripts};
    use mb_cyberpunk_coop::{COPIES, Coop, Crews, Cyberpunk, FRIENDS, config::Config};
    let actions = Arc::new(Scripts::default());
    let (config, wrong) = Config::load(&dir.join("coop.toml"));
    if let Some(why) = wrong {
        log.line(format!("co-op desligado: {why}"));
    }
    if !config.enabled {
        return actions;
    }
    log.line(format!(
        "co-op ligado; dano e saque divididos: {}",
        config.combat
    ));
    let vr = Some(Arc::new(vr_api::Source) as Arc<dyn session::VrSource>);
    let crews = Crews {
        projects: actions,
        friends: Arc::new(Actions::with_limit(FRIENDS, "corpos de amigos")),
        copies: Arc::new(Actions::with_limit(COPIES, "cópias de inimigos")),
    };
    Arc::new(Coop::new(config, Cyberpunk::new(vr_pressed), crews, vr))
}

/// O que está apertado nos controles do headset, para o saque dividido.
fn vr_pressed() -> mb_cyberpunk_coop::Pressed {
    use mb_vr::hands::{HANDS, WORLD};
    let (Some(view), Some(input)) = (WORLD.read(), HANDS.read()) else {
        return mb_cyberpunk_coop::Pressed::default();
    };
    let axes = mb_cyberpunk_camera::view::axes();
    let holding = mb_cyberpunk_hands::holding();
    let left_handed = mb_cyberpunk_hands::act::fit().left_handed;
    mb_cyberpunk_coop::Pressed {
        // O X do controle do jogo fica na mão que não atira.
        button: input.hands[usize::from(left_handed)].primary,
        hands: [0, 1].map(|h| {
            let hand = &input.hands[h];
            let closed = hand.squeeze > 0.6 && !holding[h];
            let at = view
                .place(hand.grip.filter(|_| closed)?.pose, &axes)
                .position;
            Some([at.x, at.y, at.z].map(f64::from))
        }),
    }
}

/// Nome da versão, ou o motivo para não ligar nada.
fn check(exe: &Path, version: Option<&Version>) -> Result<&'static str, String> {
    let name = exe.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    if !name.eq_ignore_ascii_case(EXECUTABLE) {
        return Err(format!("{name} não é o {EXECUTABLE}"));
    }
    let Some(version) = version else {
        return Err("o executável não informa a versão".to_string());
    };
    KNOWN_VERSIONS
        .iter()
        .find(|(file, _)| *file == version.file)
        .map(|(_, name)| *name)
        .ok_or_else(|| {
            let [a, b, c, d] = version.file;
            let [p, q, r, _] = version.product;
            format!("versão desconhecida do jogo: arquivo {a}.{b}.{c}.{d}, produto {p}.{q}.{r}")
        })
}

fn executable() -> Option<PathBuf> {
    let mut buffer = vec![0u16; 32 * 1024];
    // SAFETY: buffer com o tamanho informado; nulo = o executável.
    let n = unsafe { GetModuleFileNameW(ptr::null_mut(), buffer.as_mut_ptr(), buffer.len() as u32) }
        as usize;
    (n > 0 && n < buffer.len()).then(|| PathBuf::from(OsString::from_wide(&buffer[..n])))
}

/// Versão lida do executável já carregado, sem abrir o arquivo nem depender da `version.dll` (que outro mod pode ter
/// trocado).
fn executable_version() -> Option<Version> {
    let exe = ptr::null_mut();
    // SAFETY: recurso 1 do tipo RT_VERSION (16) do executável; ponteiro e tamanho vêm do Windows e valem enquanto o
    // processo existir.
    let data = unsafe {
        let found = FindResourceW(exe, ptr::without_provenance(1), ptr::without_provenance(16));
        if found.is_null() {
            return None;
        }
        let size = SizeofResource(exe, found) as usize;
        let data = LockResource(LoadResource(exe, found)).cast::<u8>();
        if data.is_null() {
            return None;
        }
        std::slice::from_raw_parts(data, size)
    };
    Version::from_resource(data)
}

/// O que está ao alcance de cada mão, para os dedos se prepararem: longe não muda nada, a 10 cm já é a pose inteira.
fn near_hands() -> [Option<(mb_cyberpunk_hands::fingers::Thing, f32)>; 2] {
    use mb_cyberpunk_hands::fingers::Thing;
    use mb_cyberpunk_reach::pick::What;
    mb_cyberpunk_reach::world::near().map(|near| {
        let near = near.filter(|n| n.usable)?;
        let thing = match near.what {
            What::Item | What::Container | What::Door | What::Thing => Thing::Grab,
            What::Screen => Thing::Screen,
            What::Person => return None,
        };
        Some((thing, ((0.35 - near.distance) / 0.25).clamp(0.0, 1.0)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(file: [u16; 4]) -> Version {
        Version {
            file,
            product: [2, 5, 1, 0],
            ..Version::default()
        }
    }

    #[test]
    fn known_version_is_accepted() {
        let exe = Path::new("C:/jogo/bin/x64/cyberpunk2077.exe");
        assert_eq!(check(exe, Some(&version([3, 0, 88, 65183]))), Ok("2.51"));
        assert_eq!(88 * 65536 + 65183, 5832351);
    }

    #[test]
    fn anything_else_stays_off() {
        let exe = Path::new("Cyberpunk2077.exe");
        assert!(
            check(exe, Some(&version([3, 0, 88, 65184])))
                .unwrap_err()
                .contains("versão desconhecida")
        );
        assert!(check(exe, None).is_err());
        let other = Path::new("REDEngineErrorReporter.exe");
        assert!(check(other, Some(&version([3, 0, 88, 65183]))).is_err());
    }
}

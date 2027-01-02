//! `modbridge_darksouls3.dll`: roda dentro do Dark Souls III. Quem a carrega é a proxy (`mb-proxy`, como `dinput8.dll`).
//!
//! A primeira coisa que ela faz é fechar a internet para o jogo: no online, qualquer arquivo a mais pode custar a conta. Sem essa
//! garantia ela se desliga, sem tocar em nada. Logo depois, separa os saves: com o mod, o jogo só grava na pasta do ModBridge.

#![cfg(windows)]

mod acts;
mod ambush;
mod arms;
mod asks;
mod awake;
mod beaten;
mod camera;
mod carry;
mod chests;
#[cfg(debug_assertions)]
mod console;
mod doors;
mod draws;
mod events;
mod fallen;
mod flags;
mod frame;
mod friends;
mod gentle;
mod gifts;
mod grab;
mod hands;
mod head;
mod hud;
mod invaders;
mod kinds;
mod levers;
#[cfg(debug_assertions)]
mod mirror;
mod notice;
mod objects;
mod offline;
mod open;
mod orders;
mod pad;
mod params;
mod parts;
mod person;
mod prey;
mod saves;
mod scene;
mod screen;
mod session;
mod shots;
mod smooth;
mod souls;
mod spent;
mod steady;
mod story;
mod swings;
mod tale;
mod terms;
mod texts;
mod treasure;
mod victory;
mod video;
mod vr;
mod wake;
mod walk;
mod won;
mod world;
mod worn;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use mb_d3d11::feed::{Marks, Options};
use mb_loader::filelog::FileLog;
use mb_loader::pe::{Pe, Version};
use mb_loader::{home, offline as network};
use mb_vr_d3d12::Log;

const EXECUTABLE: &str = "DarkSoulsIII.exe";
/// Versão do arquivo e nome das versões que conhecemos.
const KNOWN_VERSIONS: &[([u16; 4], &str)] = &[([1, 15, 2, 0], "1.15.2")];

/// O jogo desenha a cena em seis imagens de uma vez, e a última diz quem é personagem.
const MARKS: Marks = Marks { of: 6, index: 5 };

const ON: u32 = 0;
const OFF: u32 = 1;
const PANICKED: u32 = 2;

static VR: OnceLock<mb_vr_d3d12::Vr> = OnceLock::new();

/// Chamada pela proxy, fora do `DllMain`.
#[unsafe(no_mangle)]
pub extern "system" fn modbridge_start() -> u32 {
    std::panic::catch_unwind(start).unwrap_or(PANICKED)
}

fn start() -> u32 {
    let Ok(exe) = std::env::current_exe() else {
        return OFF;
    };
    let log = FileLog::open(exe.parent().unwrap_or(Path::new(".")), "darksouls3").in_background();
    match turn_on(&exe, &log) {
        Ok(()) => ON,
        Err(reason) => {
            log.line(format!("desligado: {reason}"));
            OFF
        }
    }
}

fn turn_on(exe: &Path, log: &FileLog) -> Result<(), String> {
    let name = exe.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    if !name.eq_ignore_ascii_case(EXECUTABLE) {
        return Err(format!("{name} não é o {EXECUTABLE}"));
    }
    network::stay_offline()?;
    log.line("a internet está fechada para o jogo enquanto o ModBridge estiver nele");
    let file = std::fs::read(exe).map_err(|e| format!("não li o executável: {e}"))?;
    let version = Pe::parse(&file).ok().and_then(|pe| pe.version());
    let version = check(version.as_ref())?;
    drop(file);
    log.line(format!("Dark Souls III {version}: versão conhecida"));
    // Antes de tudo o que mexe no jogo: um save que o mod alterou não pode ir parar na pasta de sempre.
    let home = home::find(exe.parent().unwrap_or(Path::new(".")))?;
    saves::keep_apart(&home, log)?;
    let dir = data_dir(&home);
    if !person::remember(&dir) {
        log.line(
            "o jogo fechou ao criar o corpo do amigo da outra vez: agora ele vem como um cavaleiro",
        );
    }
    // Os arquivos da NVIDIA: na pasta do jogo ou na nossa.
    let folders: Vec<_> = (exe.parent().map(Path::to_path_buf).into_iter())
        .chain([dir.clone()])
        .collect();
    if let Some(saves) = saves::folder() {
        video::prepare(saves, &dir, &folders, log);
        video::follow(dir.clone(), folders.clone(), log.clone());
    }
    offline::start(log);
    objects::watch(log.clone())?;
    if let Err(e) = pad::start() {
        log.line(format!("sem os comandos de andar e atacar: {e}"));
    }
    #[cfg(feature = "trava-conquistas")]
    {
        let prizes_log = log.clone();
        mb_steam::no_prizes::start(move |text| prizes_log.line(text));
    }
    let steam_log = log.clone();
    if let Err(e) = mb_steam::start(&home, move |text| steam_log.line(text)) {
        log.line(format!("sem os convites pela Steam: {e}"));
    }
    smooth::start(log);
    mb_menu::link::serve();
    session::start(&dir, version)?;
    let dlss_log = log.clone();
    mb_dlss::service::configure(folders, move |text| dlss_log.line(text));
    let vr_log = log.clone();
    let options = Options {
        scene: scene::look,
        marks: Some(MARKS),
        head: scene::HEAD_M,
    };
    let to_log = Log::new(move |text| vr_log.line(text));
    hud::start(&to_log);
    mb_d3d11::headset::on_wrist(hud::layout);
    let vr = vr::options(&dir, to_log.clone());
    match mb_d3d11::service::start_with_vr(&dir, options, vr, to_log) {
        // Fica até o jogo fechar: soltar desligaria.
        Ok(vr) => drop(VR.set(vr)),
        Err(e) => log.line(format!(
            "sem o VR, os quadros gerados e a baixa latência: {e}"
        )),
    }
    #[cfg(debug_assertions)]
    console::start(log, &dir);
    Ok(())
}

/// As escolhas da tela Jogar são as mesmas do menu dentro do jogo.
const MANIFEST: &str = include_str!("../../../manifest.json");

fn check(version: Option<&Version>) -> Result<&'static str, String> {
    let version = version.ok_or("o executável não informa a versão")?;
    let known = KNOWN_VERSIONS
        .iter()
        .find(|(file, _)| *file == version.file);
    known.map(|(_, name)| *name).ok_or_else(|| {
        let [a, b, c, d] = version.file;
        format!("versão desconhecida do jogo: {a}.{b}.{c}.{d}")
    })
}

/// Onde ficam a configuração e os logs.
fn data_dir(home: &Path) -> PathBuf {
    let dir = home.join("darksouls3");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_versions_are_accepted() {
        let version = |file| Version {
            file,
            product: file,
            company: Default::default(),
            description: Default::default(),
        };
        assert_eq!(check(Some(&version([1, 15, 2, 0]))), Ok("1.15.2"));
        assert!(check(Some(&version([1, 4, 1, 0]))).is_err());
        assert!(check(None).is_err());
    }
}

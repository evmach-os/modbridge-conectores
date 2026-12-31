//! `modbridge_re4_2005.dll`: roda dentro do Resident Evil 4 de 2005 (a versão da Steam, de 32 bits). Quem a carrega é a proxy
//! (`mb-proxy`, como `dinput8.dll`).
//!
//! Antes de tudo ela separa os saves: com o mod, o jogo grava na pasta do ModBridge, e a nuvem da Steam só é lida. O resto só liga
//! depois disso.

#![cfg(all(windows, target_arch = "x86"))]

use std::path::Path;

use mb_loader::filelog::FileLog;
use mb_loader::memory::{Memory, ProcessMemory, module_base};
use mb_loader::pe::Pe;
use mb_loader::steam_saves::{self, Plan};
use mb_loader::{choices, home, saves};
use mb_menu::keys::Listener;
use mb_menu::settings;
use mb_third_person::look::Taste;

mod calls;
mod control;
mod coop;
#[cfg(debug_assertions)]
mod exit;
mod foes;
mod game;
mod input;
mod legs;
mod link;
mod mash;
mod menus;
mod options;
mod pad;
mod pickup;
mod places;
mod prompt;
mod video;
mod weapons;

const EXECUTABLE: &str = "bio4.exe";
/// Data da compilação e tamanho na memória das versões que conhecemos.
const KNOWN: &[((u32, u32), &str)] = &[((0x5A61_92E5, 0x0137_D000), "1.1.0")];

const ON: u32 = 0;
const OFF: u32 = 1;
const PANICKED: u32 = 2;

/// Chamada pela proxy, fora do `DllMain`.
#[unsafe(no_mangle)]
pub extern "system" fn modbridge_start() -> u32 {
    std::panic::catch_unwind(start).unwrap_or(PANICKED)
}

fn start() -> u32 {
    let Ok(exe) = std::env::current_exe() else {
        return OFF;
    };
    let log = FileLog::open(exe.parent().unwrap_or(Path::new(".")), "re4-2005").in_background();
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
    let file = std::fs::read(exe).map_err(|e| format!("não li o executável: {e}"))?;
    let pe = Pe::parse(&file).map_err(|e| e.to_string())?;
    let version = check(pe.stamp())?;
    log.line(format!(
        "Resident Evil 4 (2005) {version}: versão conhecida"
    ));
    let home = home::find(exe.parent().unwrap_or(Path::new(".")))?;
    let ours = saves::folder(&home, "re4-2005");
    let to_log = log.clone();
    let shown = ours.display().to_string();
    let ready = move |done: Result<usize, String>| match done {
        Ok(count) => {
            if count > 0 {
                to_log.line(format!("{count} arquivos copiados da nuvem da Steam"));
            }
            to_log.line(format!("com o mod, os saves ficam em {shown}"));
        }
        Err(reason) => to_log.line(format!("desligado: {reason}")),
    };
    let plan = Plan {
        ours,
        save: ".sav",
        ready: Box::new(ready),
    };
    steam_saves::keep_apart("steam_api.dll", plan)?;
    // Quem já pegou a nuvem antes de nós pode ter lido um save dela.
    let cloud = ProcessMemory.u32(module_base() + places::CLOUD);
    if cloud != Some(0) && !steam_saves::asked() {
        return Err("o jogo já tinha aberto a nuvem da Steam".into());
    }
    // Sem isso o jogo só segue com as opções de sempre.
    if let Err(reason) = options::keep_apart(&home, log) {
        log.line(format!("as opções do jogo seguem as de sempre: {reason}"));
    }
    video::start(log)?;
    if !mash::start() {
        log.line("apertar depressa: segue como no jogo");
    }
    let dir = home.join("re4-2005");
    if choices::read(&dir, "controls").as_deref() == Some("classic") {
        log.line("controles clássicos: a câmera e os comandos seguem os do jogo");
    } else {
        foes::adapt(choices::read(&dir, "foes").as_deref() != Some("original"));
        pad::start(log)?;
        let read = |key: &str| choices::read(&dir, key);
        input::choose(|key| read(key)?.parse().ok());
        let wants = control::Wants {
            taste: Taste::new(
                read("mouse").as_deref(),
                read("stick").as_deref(),
                read("vertical").as_deref() == Some("inverted"),
            ),
            tap_to_aim: read("aim").as_deref() == Some("tap"),
        };
        control::start(log, wants)?;
        if read("pickup").as_deref() == Some("original") {
            log.line("pegar itens: com a tela do jogo");
        } else if let Err(reason) = pickup::start() {
            log.line(reason);
        }
    }
    menu(&dir, log);
    if let Err(reason) = link::start(&dir, version, log) {
        log.line(format!("sem a ligação dos mods: {reason}"));
    }
    #[cfg(debug_assertions)]
    exit::watch(log)?;
    Ok(())
}

/// O menu do F8. As escolhas são as mesmas da tela Jogar, e ficam no mesmo arquivo; quem desenha é o [`video`].
fn menu(dir: &Path, log: &FileLog) {
    const MANIFEST: &str = include_str!("../../../manifest.json");
    // O ritmo do quadro já é o nosso: não há baixa latência a escolher.
    let image = settings::Image {
        dlss: true,
        ..Default::default()
    };
    let mut monitor = settings::monitor(image);
    // O programa da imagem lê estas duas ao abrir o jogo.
    for s in &mut monitor {
        s.reopen = true;
    }
    let catalog = mb_menu::Catalog {
        room: true,
        mods: settings::of_manifest(MANIFEST, &[]),
        monitor,
        ..Default::default()
    };
    mb_menu::setup(dir.join("vr.toml"), catalog, |_| {});
    mb_menu::link::serve();
    match Listener::start(Vec::new()) {
        Ok(listener) => listener.forever(),
        Err(e) => log.line(format!("sem o menu do F8: {e}")),
    }
}

fn check(stamp: (u32, u32)) -> Result<&'static str, String> {
    let known = KNOWN.iter().find(|(s, _)| *s == stamp);
    known.map(|(_, name)| *name).ok_or_else(|| {
        let (date, size) = stamp;
        format!("versão desconhecida do jogo: {date:08X}-{size:X}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_versions_are_accepted() {
        assert_eq!(check((0x5A61_92E5, 0x0137_D000)), Ok("1.1.0"));
        assert!(check((0x5A61_92E5, 0x0137_E000)).is_err());
    }
}

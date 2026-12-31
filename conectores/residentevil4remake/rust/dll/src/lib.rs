//! `modbridge_re4.dll`: roda dentro do Resident Evil 4 (remake). Quem a carrega é a proxy (`mb-proxy`, como `dinput8.dll`).
//!
//! Antes de tudo ela separa os saves: com o mod, o jogo grava na pasta do ModBridge. O resto só liga depois disso.

#![cfg(all(windows, target_arch = "x86_64"))]

mod acts;
mod arms;
mod bag;
mod bars;
mod blade;
mod camera;
mod carry;
mod coop;
mod dummies;
mod effects;
mod gaze;
mod grenade;
mod hands;
mod hud;
mod hurry;
mod image;
mod laser;
mod link;
mod magazine;
mod menus;
#[cfg(debug_assertions)]
mod near;
mod offers;
mod others;
mod pace;
mod pad;
mod places;
mod player;
mod ray;
mod saves;
mod scenes;
mod scope;
#[cfg(debug_assertions)]
mod shot;
mod sights;
mod signs;
mod size;
mod torch;
mod vr;
mod wall;

use std::path::Path;

use mb_loader::filelog::FileLog;
use mb_loader::home;
use mb_loader::pe::Pe;

const EXECUTABLE: &str = "re4.exe";
/// Data da compilação e tamanho na memória das versões que conhecemos.
const KNOWN: &[((u32, u32), &str)] = &[((0x69A8_F652, 0x0E40_5000), "22377325")];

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
    let log = FileLog::open(exe.parent().unwrap_or(Path::new(".")), "re4").in_background();
    #[cfg(feature = "trava-conquistas")]
    {
        let prizes_log = log.clone();
        mb_steam::no_prizes::start(move |text| prizes_log.line(text));
        no_reporter(&exe, &log);
    }
    match turn_on(&exe, &log) {
        Ok(()) => ON,
        Err(reason) => {
            log.line(format!("desligado: {reason}"));
            OFF
        }
    }
}

/// O relator da Capcom junta dados do computador da pessoa: num teste ele não abre. O primeiro número que ele recebe é o lugar da exceção.
#[cfg(feature = "trava-conquistas")]
fn no_reporter(exe: &Path, log: &FileLog) {
    let place = |line: &str| usize::from_str_radix(line.split(' ').next()?, 16).ok();
    let home = home::find(exe.parent().unwrap_or(Path::new(".")));
    let done = home.and_then(|home| {
        mb_loader::crash::instead_of("CrashReport.exe", home.join("quedas"), log, place)
    });
    match done {
        Ok(()) => log.line("relator de erros do jogo desligado (teste)"),
        Err(e) => log.line(format!("relator de erros do jogo continua ligado: {e}")),
    }
}

fn turn_on(exe: &Path, log: &FileLog) -> Result<(), String> {
    let name = exe.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    if !name.eq_ignore_ascii_case(EXECUTABLE) {
        return Err(format!("{name} não é o {EXECUTABLE}"));
    }
    // Primeiro os saves: o jogo abre a Steam logo, e não espera.
    let game = exe.parent().unwrap_or(Path::new("."));
    let home = home::find(game)?;
    let saves = saves::arm(game, &home, log)?;
    // Para comparar com o jogo como ele é, sem largar a trava e os saves separados: nada mais entra, só o controle por arquivo.
    #[cfg(feature = "trava-conquistas")]
    if std::env::var_os("MODBRIDGE_SO_A_TRAVA").is_some() {
        saves::wait(saves, log)?;
        pad::start(log);
        log.line("só a trava e os saves (teste): o resto do ModBridge ficou de fora");
        return Ok(());
    }
    // Numa versão de teste, uma placa travada diz em que comando parou. Tem de vir antes de o jogo criar o device.
    #[cfg(debug_assertions)]
    if let Err(e) = mb_vr_d3d12::lost::keep_details() {
        log.line(format!("sem os detalhes de uma perda da placa: {e}"));
    }
    // Só anota o que o jogo cria na placa, e tem de ver desde o começo. Demora mais de 1 s: cria um device.
    image::watch(log);
    saves::wait(saves, log)?;
    let file = std::fs::read(exe).map_err(|e| format!("não li o executável: {e}"))?;
    let version = check(Pe::parse(&file).map_err(|e| e.to_string())?.stamp())?;
    log.line(format!("Resident Evil 4 {version}: versão conhecida"));
    #[cfg(debug_assertions)]
    mb_loader::pad::script::start();
    pad::start(log);
    let data = home.join("re4");
    scenes::start(&data, log);
    hud::start(log);
    vr::start(&home.join("re4"), log).map_err(|e| format!("VR: {e}"))?;
    size::start(log).map_err(|e| format!("tamanho da imagem: {e}"))?;
    camera::start(log).map_err(|e| format!("câmera: {e}"))?;
    if let Err(e) = mb_loader::hang::watch(log, camera::frames) {
        log.line(format!("sem o vigia de travamentos: {e}"));
    }
    mb_menu::link::serve();
    let steam_log = log.clone();
    if let Err(e) = mb_steam::start(&home, move |text| steam_log.line(text)) {
        log.line(format!("sem os convites pela Steam: {e}"));
    }
    link::start(home.join("re4"), version, log).map_err(|e| format!("mods: {e}"))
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
        assert_eq!(check((0x69A8_F652, 0x0E40_5000)), Ok("22377325"));
        assert!(check((0x69A8_F653, 0x0E40_5000)).is_err());
    }
}

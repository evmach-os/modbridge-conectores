//! Só na compilação de desenvolvimento, com o headset simulado: o jogo lê e grava numa cópia, e nada mais no disco muda.
//!
//! `MODBRIDGE_AREA_TESTE` diz a pasta da cópia: `salvos` faz o papel dos saves, `opcoes` o das opções do jogo e `mod` o da pasta do
//! ModBridge. Quem prende é [`mb_loader::confine`]; aqui ficam as pastas deste jogo e a prova de que valeu. Sem a prova o jogo é
//! fechado: antes, ele pedia "Jogos Salvos" por outro caminho e gravou na pasta da pessoa.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::time::Duration;

use mb_loader::confine;
use mb_loader::filelog::FileLog;
use mb_loader::saves::Folders;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};

/// O arquivo que só existe na cópia: lido pelo caminho da pessoa, prova o desvio.
const PROOF: &str = "prova.txt";

static PROVED: AtomicBool = AtomicBool::new(false);
/// O roteiro liberou o jogo para gravar.
static FREE: AtomicBool = AtomicBool::new(false);

/// Antes de o jogo ler os saves. Sem o headset simulado, não faz nada; com ele, ou o disco está preso ou o jogo fecha.
pub fn confine(log: &FileLog, exe_dir: &Path) {
    let Some(sim) = std::env::var_os("MODBRIDGE_SIM_DIR") else {
        return;
    };
    match hold(Path::new(&sim), exe_dir) {
        Ok(()) => {
            PROVED.store(true, SeqCst);
            log.line("teste: o jogo está preso na cópia, com prova");
        }
        Err(e) => {
            log.line(format!("teste: FECHANDO o jogo, sem a cópia: {e}"));
            // Sem despedida: ao sair do jeito normal, o jogo gravaria as opções.
            // SAFETY: encerra este processo.
            unsafe { TerminateProcess(GetCurrentProcess(), 9) };
        }
    }
    let log = log.clone();
    std::thread::spawn(move || {
        loop {
            for name in confine::take_refused() {
                log.line(format!("teste: recusei gravar em {name}"));
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

fn hold(sim: &Path, exe_dir: &Path) -> Result<(), String> {
    // Com o número do jogo a Steam o acompanha, e ao fechar manda a pasta de saves para a nuvem.
    for name in ["SteamAppId", "SteamGameId", "SteamOverlayGameId"] {
        if std::env::var_os(name).is_some() {
            return Err(format!("a variável {name} liga o jogo à Steam"));
        }
    }
    let id = Path::new("steam_appid.txt");
    if id.exists() || exe_dir.join(id).exists() {
        return Err("o steam_appid.txt liga o jogo à Steam".into());
    }
    let place = |name: &str| {
        let dir = std::env::var_os(name).ok_or(format!("sem a variável {name}"));
        dir.map(PathBuf::from)
    };
    let area = place("MODBRIDGE_AREA_TESTE")?;
    let (home, local) = (place("USERPROFILE")?, place("LOCALAPPDATA")?);
    let pairs = [
        (home.join("Saved Games").join("CD Projekt Red"), "salvos"),
        (local.join("CD Projekt Red"), "opcoes"),
        (local.join("ModBridge").join("cyberpunk"), "mod"),
    ];
    let folders = pairs.map(|(original, name)| Folders {
        original,
        ours: area.join(name),
        save: "",
    });
    // A memória de imagens prontas da placa não é da pessoa, e sem ela cada abertura demoraria muito mais.
    let also = [
        sim.to_path_buf(),
        exe_dir.join(mb_loader::filelog::FILE_NAME),
        local.join("NVIDIA"),
        home.join("AppData").join("LocalLow").join("NVIDIA"),
        local.join("D3DSCache"),
    ];
    confine::start(&folders, &also)?;
    for pair in &folders {
        let secret = fs::read_to_string(pair.ours.join(PROOF)).map_err(|e| e.to_string())?;
        let seen = fs::read_to_string(pair.original.join(PROOF)).unwrap_or_default();
        if secret.is_empty() || seen != secret {
            return Err(format!("{} não foi desviada", pair.original.display()));
        }
    }
    // Numa pasta do roteiro, ao lado das outras: se passar, ninguém perde nada.
    if fs::write(area.join("proibida").join(PROOF), "x").is_ok() || confine::refused() == 0 {
        return Err("uma gravação fora da cópia passou".into());
    }
    Ok(())
}

/// `true` = o jogo pode gravar. Só com a prova.
pub fn set_free(on: bool) -> Result<(), String> {
    if on && !PROVED.load(SeqCst) {
        return Err("sem a prova da cópia: gravaria na pasta da pessoa".into());
    }
    FREE.store(on, SeqCst);
    Ok(())
}

pub fn free() -> bool {
    FREE.load(SeqCst)
}

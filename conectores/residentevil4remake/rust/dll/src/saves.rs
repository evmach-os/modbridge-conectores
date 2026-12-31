//! Os saves: o jogo os guarda pela nuvem da Steam; com o mod, eles ficam na pasta do ModBridge.

use std::path::{Path, PathBuf};
use std::sync::{OnceLock, mpsc};
use std::time::Duration;

use mb_loader::filelog::FileLog;
use mb_loader::saves::folder;
use mb_loader::steam_saves_16::{self, Plan};

const SAVE: &str = ".bin";
static OURS: OnceLock<PathBuf> = OnceLock::new();

/// A pasta dos saves desta partida, para a cópia que a sala faz antes de mexer neles. `None` = o jogo ainda não a pediu.
pub fn in_use() -> Option<&'static Path> {
    OURS.get().map(PathBuf::as_path)
}
/// O jogo pede a nuvem segundos depois de abrir.
const PATIENCE: Duration = Duration::from_secs(120);

/// A troca já está armada; falta o jogo pedir a nuvem.
pub struct Armed {
    ours: PathBuf,
    told: mpsc::Receiver<Result<usize, String>>,
}

/// Arma a troca. É a primeira coisa de todas, e rápida: o jogo abre a Steam logo, e depois é tarde.
pub fn arm(game: &Path, home: &Path, log: &FileLog) -> Result<Armed, String> {
    let ours = folder(home, "re4");
    let (tell, told) = mpsc::channel();
    let plan = Plan {
        ours: ours.clone(),
        save: SAVE,
        ready: Box::new(move |result| {
            let _ = tell.send(result);
        }),
    };
    #[cfg(debug_assertions)]
    {
        static LOG: OnceLock<FileLog> = OnceLock::new();
        let _ = LOG.set(log.clone());
        let _ = steam_saves_16::TOLD.set(|line| {
            if let Some(log) = LOG.get() {
                log.line(format!("nuvem: {line}"));
            }
        });
    }
    steam_saves_16::keep_apart(&game.join("steam_api64.dll"), plan)?;
    log.line("saves: troca armada");
    Ok(Armed { ours, told })
}

/// Volta quando o jogo já está na nossa pasta. Em erro, ele segue na nuvem dele, e o mod não pode ligar.
pub fn wait(Armed { ours, told }: Armed, log: &FileLog) -> Result<(), String> {
    let count = (told.recv_timeout(PATIENCE))
        .map_err(|_| "o jogo não pediu a nuvem da Steam: não sei onde ele grava")??;
    if count > 0 {
        log.line(format!("{count} arquivos copiados da nuvem da Steam"));
    }
    log.line(format!("com o mod, os saves ficam em {}", ours.display()));
    _ = OURS.set(ours);
    let log = log.clone();
    std::thread::spawn(move || {
        while steam_saves_16::served() == 0 {
            std::thread::sleep(Duration::from_secs(1));
        }
        log.line("saves: o jogo já usa a pasta do ModBridge");
    });
    Ok(())
}

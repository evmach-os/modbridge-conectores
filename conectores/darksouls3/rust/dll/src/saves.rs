//! Onde o jogo guarda os saves, e para onde vão com o mod.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use mb_loader::filelog::FileLog;
use mb_loader::memory::{Memory, ProcessMemory};
use mb_loader::saves::{self, Folders};
use windows_sys::Win32::UI::Shell::{CSIDL_APPDATA, SHGetFolderPathW};

use crate::objects;

const SAVE: &str = ".sl2";

static OURS: OnceLock<PathBuf> = OnceLock::new();

/// A pasta dos saves com o mod, já em uso.
pub fn folder() -> Option<&'static PathBuf> {
    OURS.get()
}

/// Daqui em diante o jogo só mexe na nossa pasta. Em erro, ele segue na dele, e o mod não pode ligar.
pub fn keep_apart(home: &Path, log: &FileLog) -> Result<(), String> {
    let folders = Folders {
        original: original().ok_or("não achei a pasta dos saves")?,
        ours: saves::folder(home, "darksouls3"),
        save: SAVE,
    };
    let count = saves::prepare(&folders)?;
    if count > 0 {
        log.line(format!("{count} arquivos copiados da pasta dos saves"));
    }
    saves::redirect(&folders, untouched)?;
    log.line(format!(
        "com o mod, os saves ficam em {}",
        folders.ours.display()
    ));
    let _ = OURS.set(folders.ours);
    Ok(())
}

/// O jogo ainda não leu os saves: ele os lê depois de criar o objeto com os dados da partida.
fn untouched() -> bool {
    let data = objects::place(objects::GAME_DATA);
    ProcessMemory.u64(data) == Some(0)
}

/// A pergunta é a mesma do jogo.
fn original() -> Option<PathBuf> {
    let mut path = [0u16; 260];
    // SAFETY: espaço do tamanho que a função pede.
    let result = unsafe {
        SHGetFolderPathW(
            std::ptr::null_mut(),
            CSIDL_APPDATA as i32,
            std::ptr::null_mut(),
            0,
            path.as_mut_ptr(),
        )
    };
    let len = path.iter().position(|c| *c == 0)?;
    (result == 0 && len > 0)
        .then(|| PathBuf::from(OsString::from_wide(&path[..len])).join("DarkSoulsIII"))
}

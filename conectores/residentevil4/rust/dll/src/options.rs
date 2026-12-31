//! As opções do jogo com o mod: uma cópia, à parte das de sempre, como nos saves. Na primeira vez o borrão de movimento do jogo é
//! desligado na cópia: ele mistura cada quadro com o anterior, e com a câmera livre tudo o que se move sai em dobro. No menu do jogo ele
//! pode ser ligado de novo, e aí fica ligado.

use std::fs;
use std::path::{Path, PathBuf};

use mb_loader::filelog::FileLog;
use mb_loader::saves::{self, Folders};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_Documents, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

const FILE: &str = "config.ini";
/// Existe depois que a cópia recebeu os ajustes: eles só são feitos uma vez.
const DONE: &str = "ajustes-do-modbridge.txt";

pub fn keep_apart(home: &Path, log: &FileLog) -> Result<(), String> {
    let folders = Folders {
        original: documents()
            .ok_or("não achei a pasta Documentos")?
            .join("My Games/Capcom/RE4"),
        ours: saves::folder(home, "re4-2005-opcoes"),
        save: ".ini",
    };
    saves::prepare(&folders)?;
    adjust(&folders.ours).map_err(|e| format!("não ajustei as opções: {e}"))?;
    // O jogo lê as opções depois de carregar as DLLs: aqui ele ainda não começou.
    saves::redirect(&folders, || true)?;
    log.line(format!(
        "com o mod, as opções do jogo ficam em {}",
        folders.ours.display()
    ));
    Ok(())
}

fn adjust(ours: &Path) -> std::io::Result<()> {
    let (file, done) = (ours.join(FILE), ours.join(DONE));
    if done.exists() || !file.exists() {
        return Ok(());
    }
    // O arquivo do jogo é só ASCII; os bytes são mantidos como estão.
    let old = fs::read(&file)?;
    let on = b"motionblurEnabled 1";
    if let Some(at) = old.windows(on.len()).position(|w| w == on) {
        let mut new = old;
        new[at + on.len() - 1] = b'0';
        fs::write(&file, new)?;
    }
    fs::write(
        done,
        "Borrão de movimento desligado uma vez; o que for mudado no jogo depois vale.\r\n",
    )
}

fn documents() -> Option<PathBuf> {
    // SAFETY: o texto que o Windows devolve é lido e solto uma vez.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Documents, KF_FLAG_DEFAULT, None).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0.cast()));
        text.map(PathBuf::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_blur_is_turned_off_once_and_the_persons_choice_stays() {
        let dir = std::env::temp_dir().join(format!("mb-re4-opcoes-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        adjust(&dir).unwrap();
        let file = dir.join(FILE);
        fs::write(&file, "vsync 1\r\nmotionblurEnabled 1\r\nsubtitle 0\r\n").unwrap();
        adjust(&dir).unwrap();
        let off = "vsync 1\r\nmotionblurEnabled 0\r\nsubtitle 0\r\n";
        assert_eq!(fs::read_to_string(&file).unwrap(), off);
        fs::write(&file, "motionblurEnabled 1").unwrap();
        adjust(&dir).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "motionblurEnabled 1");
        fs::remove_dir_all(dir).unwrap();
    }
}

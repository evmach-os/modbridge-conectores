//! A imagem do jogo: pela peça comum do DirectX 9.

use std::sync::atomic::{AtomicBool, Ordering};

use mb_d3d9::device::{self, Options};
use mb_d3d9::send::{self, Look};
use mb_loader::filelog::FileLog;
use mb_loader::home;
use mb_loader::memory::{Memory, ProcessMemory, module_base};

use crate::places;

pub mod crowd;
#[cfg(debug_assertions)]
mod proof;

/// A pasta deste jogo nos dados do ModBridge.
const GAME: &str = "re4-2005";
/// O jogo conta em milímetros.
const METRE: f32 = 1000.0;
/// Da câmera para o mundo: três linhas de quatro números, no controle da câmera. A posição é a última coluna.
const VIEW: u64 = 0x0087_02D0 + 0x60;

/// Tem de vir antes de o jogo abrir o vídeo dele.
pub fn start(log: &FileLog) -> Result<(), String> {
    let to_log = log.clone();
    let sends = log.clone();
    let menu_told = AtomicBool::new(false);
    device::start(Options {
        borderless: true,
        own_pace: true,
        log: Box::new(move |line| to_log.line(line)),
        frame: Box::new(move |device| {
            if let Some(gap) = crate::control::mark() {
                let _ = mb_d3d9::mark::cross(device, gap);
            }
            #[cfg(debug_assertions)]
            proof::photo(device);
            if let Err(why) = mb_d3d9::menu::draw(device)
                && !menu_told.swap(true, Ordering::Relaxed)
            {
                sends.line(format!("o menu do ModBridge não aparece na tela: {why}"));
            }
            if let Err(why) = send::frame(device) {
                sends.line(why);
            }
            #[cfg(debug_assertions)]
            proof::frame(device, &sends);
        }),
    })?;
    if ProcessMemory.u32(module_base() + places::DEVICE) != Some(0) {
        return Err("o jogo abriu o vídeo antes do mod".into());
    }
    if let Err(why) = beside() {
        log.line(format!("sem o DLSS e os quadros gerados: {why}"));
    }
    Ok(())
}

/// O contrário de um giro com deslocamento.
fn inverse(m: &[[f32; 4]; 3]) -> [[f32; 4]; 3] {
    [0, 1, 2].map(|i| {
        let [x, y, z] = [m[0][i], m[1][i], m[2][i]];
        [x, y, z, -(x * m[0][3] + y * m[1][3] + z * m[2][3])]
    })
}

/// A câmera com que o quadro foi feito, e quem anda nele, em metros.
fn look() -> Option<Look> {
    let world: [u8; 48] = ProcessMemory.array(module_base() + VIEW)?;
    let world = crowd::matrix(&world, 0);
    Some(Look {
        view: inverse(&world),
        bones: crowd::bones(world.map(|r| r[3])),
    })
}

/// Abre o programa da imagem, que fica ao lado do jogo. As escolhas estão na pasta de dados dele.
fn beside() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let folder = exe.parent().ok_or("o jogo não tem pasta")?;
    let program = folder.join(send::PROGRAM);
    if !program.is_file() {
        return Err(format!("falta o {}", send::PROGRAM));
    }
    let choices = home::find(folder)?.join(GAME);
    std::fs::create_dir_all(&choices).map_err(|e| e.to_string())?;
    send::start(send::Options {
        program,
        choices,
        look,
        metre: METRE,
        number: cfg!(debug_assertions) && std::env::var_os("MODBRIDGE_PROVA").is_some(),
    })
}

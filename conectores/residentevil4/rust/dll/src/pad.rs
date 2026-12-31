//! O controle, como o jogo o recebe: pelo XInput, que ele importa por número.

use std::sync::OnceLock;

use mb_loader::filelog::FileLog;
use mb_loader::pad::{Game, Gamepad, hook};

static LOG: OnceLock<FileLog> = OnceLock::new();

pub fn start(log: &FileLog) -> Result<(), String> {
    let _ = LOG.set(log.clone());
    hook::read_imported("XINPUT1_3.dll", hook::GET_STATE, &Controller)
}

struct Controller;

impl Game for Controller {
    fn pad(&self, real: Option<Gamepad>) -> Option<Gamepad> {
        #[cfg(debug_assertions)]
        let real = script::now().or(real);
        let mut pad = real;
        crate::control::pad(pad.as_mut());
        pad
    }
}

/// Nas provas, cada mudança das ações que o jogo juntou, com o aparelho em uso (0 teclado, 1 mouse, 2 controle) e a tela aberta.
#[cfg(debug_assertions)]
pub fn keys(raw: u32) {
    use mb_loader::memory::{Memory, ProcessMemory, module_base};
    static LAST: std::sync::Mutex<[u32; 3]> = std::sync::Mutex::new([0; 3]);
    let get = |at: u64| ProcessMemory.u32(module_base() + at).unwrap_or_default();
    let now = [raw, get(0x0080_6F44), get(crate::places::SCREEN)];
    static FRAME: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    if FRAME
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        .is_multiple_of(120)
        && let Some(log) = LOG.get()
    {
        log.line(format!(
            "leituras do teclado (com resposta, sem): {:?}",
            mb_dinput::typed()
        ));
    }
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if *last != now
        && let Some(log) = LOG.get()
    {
        *last = now;
        log.line(format!(
            "teclas: {raw:x}, aparelho {}, tela {}",
            now[1] as i32, now[2]
        ));
    }
}

/// Nas provas, o controle vem do arquivo de [`mb_loader::pad::script`], contado da partida aberta; antes disso, os menus e as cenas são pulados.
/// Depois dos analógicos, cada linha pode ter `mx my ações tecla` (o que o mouse anda por quadro, as ações do teclado, nos bits de `places::held`,
/// em decimal, e uma tecla) e `x y botões tecla`, o mouse e o teclado como o jogo os lê.
///
/// Uma vez por segundo, o registro diz como está a partida.
#[cfg(debug_assertions)]
mod script {
    use super::LOG;
    use mb_loader::pad::Gamepad;
    use mb_loader::pad::script::{self as file, Step};
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;

    struct Script {
        file: file::Script,
        begun: Instant,
        /// Quando a partida abriu: é daí que as linhas contam.
        playing: Option<Instant>,
        /// A última vez que a pessoa mandava no corpo ou na câmera.
        seen: Instant,
        told: u64,
        doing: [u8; 4],
    }

    static SCRIPT: OnceLock<Option<Mutex<Script>>> = OnceLock::new();

    fn read() -> Option<Mutex<Script>> {
        let text = std::fs::read_to_string(std::env::var_os(file::FILE)?).ok()?;
        Some(Mutex::new(Script {
            file: file::Script::read(&text),
            seen: Instant::now(),
            begun: Instant::now(),
            playing: None,
            told: 0,
            doing: [0; 4],
        }))
    }

    pub fn now() -> Option<Gamepad> {
        let script = SCRIPT.get_or_init(read).as_ref()?;
        let mut script = script.lock().unwrap_or_else(|e| e.into_inner());
        let ms = script.begun.elapsed().as_millis();
        // Um estado por segundo no registro: é o que diz se o personagem andou.
        let second = (ms / 1000) as u64 + 1;
        if second > script.told {
            script.told = second;
            if let Some(log) = LOG.get() {
                let body = crate::game::body();
                let camera = crate::game::camera();
                log.line(format!(
                    "{second}s {body:.1?} câmera {camera:.0?} {} {}",
                    crate::control::told(),
                    body.map_or(String::new(), |b| crate::foes::told(b.position))
                ));
            }
        }
        // Cada mudança do que o corpo faz, menos a do último número, que é só a parte do movimento.
        if let (Some(log), Some(body)) = (LOG.get(), crate::game::body())
            && script.playing.is_some()
            && body.doing[..3] != script.doing[..3]
        {
            script.doing = body.doing;
            log.line(format!("faz {:?} em {:.0?}", body.doing, body.position));
        }
        if script.playing.is_none()
            && crate::game::body().is_some_and(|b| b.free() && b.position != [0.0; 3])
        {
            script.playing = Some(Instant::now());
        }
        let Some(playing) = script.playing else {
            // Com `MODBRIDGE_CENAS`, depois desses segundos nada mais é apertado: a cena de abertura passa inteira.
            let watch = std::env::var("MODBRIDGE_CENAS")
                .ok()
                .and_then(|v| v.parse::<u128>().ok());
            if watch.is_some_and(|from| ms > from * 1000) {
                return Some(Gamepad {
                    ..Gamepad::default()
                });
            }
            // Menus e cenas: avançar, pular, voltar.
            let buttons = [0x1000, 0x0010, 0x1000, 0x0020][(ms / 700 % 4) as usize];
            return Some(Gamepad {
                buttons: if ms % 700 < 200 { buttons } else { 0 },
                ..Gamepad::default()
            });
        };
        let since = playing.elapsed();
        if script.file.repeats(since) {
            // Numa cena, ou numa tela que se abriu, pular e fechar.
            if crate::control::playing() {
                script.seen = Instant::now();
            } else if script.seen.elapsed().as_millis() > 3000 {
                let buttons =
                    [0x0010, 0x1000, 0x2000, 1, 0x1000, 1, 0x1000, 0x20][(ms / 500 % 8) as usize];
                crate::control::pretend([0; 4]);
                return Some(Gamepad {
                    buttons: if ms % 500 < 150 { buttons } else { 0 },
                    ..Gamepad::default()
                });
            }
        }
        let Step { pad, more, .. } = script.file.at(since)?;
        let n = |i: usize| more.get(i).copied().unwrap_or(0);
        crate::control::pretend([0, 1, 2, 3].map(n));
        // O mouse como o jogo o lê, e uma tecla (`DIK_*`).
        let [x, y, buttons, typed] = [4, 5, 6, 7].map(n);
        mb_dinput::pretend(([x, y, buttons] != [0; 3]).then_some([x, y, buttons]));
        mb_dinput::pretend_key(typed as u8);
        Some(*pad)
    }
}

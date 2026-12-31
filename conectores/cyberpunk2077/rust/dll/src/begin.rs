//! O que a abertura sem teclado ([`mb_vr_d3d12::begin`]) pergunta a este jogo.

use std::cell::RefCell;
use std::mem::ManuallyDrop;
use std::sync::Once;
use std::time::{Duration, Instant};

use mb_cyberpunk_call::Inside;
use mb_vr_d3d12::Log;
use mb_vr_d3d12::begin::{self, Begin, No};
pub use mb_vr_d3d12::begin::{in_world, ready};
use mb_vr_d3d12::config::VrConfig;

use crate::VR;
use crate::save::{self, Check};

/// O jogo demora a aceitar o gancho enquanto abre.
const RETRY: Duration = Duration::from_millis(500);

thread_local! {
    /// Nunca é solto: guarda um objeto do jogo, e a thread dele só termina quando ele fecha.
    static CHECK: RefCell<ManuallyDrop<Check>> = RefCell::default();
}

/// O arquivo mudou. Só passa a perguntar ao jogo se ele pede o VR: no monitor, nada disto existe.
pub fn configure(config: &VrConfig, log: &Log) {
    begin::configure(config);
    crate::wish::configure(config);
    static ONCE: Once = Once::new();
    if !config.enabled {
        return;
    }
    ONCE.call_once(|| {
        let log = Log::clone(log);
        let work = move || {
            while mb_cyberpunk_call::turn_on().is_err() {
                std::thread::sleep(RETRY);
            }
            let mut begin = Begin::new(log);
            mb_cyberpunk_call::every_frame(move |inside| {
                begin.frame(Instant::now(), &mut Game(inside), VR.get());
            });
        };
        let _ = std::thread::Builder::new()
            .name("mb-comeco".into())
            .spawn(work);
    });
}

struct Game<'a>(&'a Inside);

impl begin::Game for Game<'_> {
    fn at_main_menu(&mut self) -> Option<bool> {
        save::at_main_menu(self.0).ok()
    }

    fn has_world(&mut self) -> bool {
        self.0.player().is_some()
            && save::reasons(self.0)
                .is_ok_and(|r| !r.iter().any(|r| r == "LoadingScreen" || r == "MainMenu"))
    }

    /// O jogo trata os vídeos de abertura como a tela de carregamento.
    fn loading(&mut self) -> bool {
        save::reasons(self.0).is_ok_and(|r| r.iter().any(|r| r == "LoadingScreen"))
    }

    fn pass_screen(&mut self) {
        mb_cyberpunk_hands::pass_screen();
    }

    fn last_save(&mut self) -> Result<String, No> {
        CHECK.with_borrow_mut(|check| check.step(self.0).map(|save| save.name))
    }

    fn open_last(&mut self) -> Result<(), String> {
        save::open_last(self.0)
    }
}

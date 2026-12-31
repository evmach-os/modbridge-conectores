//! Há um menu do jogo ou a tela de carregamento na frente? Inventário, mapa, pausa e modo foto mostram uma imagem só, feita
//! com a lente do jogo, na mesma tela parada do modo `screen`. O carregamento cobre um mundo que já está sendo desenhado.

use std::sync::Once;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::time::{Duration, Instant};

use mb_cyberpunk_call::Inside;
use mb_cyberpunk_stereo::wide;
use mb_cyberpunk_touch::world::in_menu;

/// O jogo precisa ficar este tempo sem jogador, ou carregando, para valer: numa travada a resposta falha por um quadro.
const SURE: Duration = Duration::from_millis(60);
/// Perguntar pelo carregamento custa uns 80 µs: em todo quadro, só depois do primeiro "sim".
const LOADING_EVERY: Duration = Duration::from_millis(100);

static WATCHING: AtomicBool = AtomicBool::new(false);
static OPEN: AtomicBool = AtomicBool::new(false);
static LOADING: AtomicBool = AtomicBool::new(false);
/// Perguntas de cada tipo (carregamento, menu), e quanto levaram, em ns.
static ASKED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static SPENT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Passa a perguntar ao jogo. Enquanto houver um menu, a lente é a do jogo.
pub fn watch() -> Result<(), String> {
    static ONCE: Once = Once::new();
    mb_cyberpunk_call::turn_on()?;
    ONCE.call_once(|| {
        let [mut covered, mut alone] = [Lasting::default(), Lasting::default()];
        let mut asked = None::<Instant>;
        mb_cyberpunk_call::every_frame(move |inside| {
            if WATCHING.load(Acquire) {
                let now = Instant::now();
                let doubt = covered.0.is_some() && !LOADING.load(Relaxed);
                if doubt || asked.is_none_or(|t| now - t >= LOADING_EVERY) {
                    asked = Some(now);
                    let load = timed(0, || loading(inside)).unwrap_or(false);
                    LOADING.store(covered.step(load, now), Release);
                }
                // No menu principal não há jogador. Sem resposta, não há menu sobre o mundo.
                let menu = timed(1, || in_menu(inside)).unwrap_or(false);
                let alone = alone.step(inside.player().is_none(), now);
                set(
                    alone || menu,
                    if menu { "menu aberto" } else { "sem jogador" },
                );
            }
        });
    });
    WATCHING.store(true, SeqCst);
    Ok(())
}

/// Uma resposta que só vale depois de se repetir por [`SURE`]. O "não" vale na hora.
#[derive(Default)]
struct Lasting(Option<Instant>);

impl Lasting {
    fn step(&mut self, yes: bool, now: Instant) -> bool {
        if !yes {
            self.0 = None;
            return false;
        }
        now - *self.0.get_or_insert(now) >= SURE
    }
}

fn timed<T>(what: usize, ask: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let answer = ask();
    SPENT[what].fetch_add(start.elapsed().as_nanos() as u64, Relaxed);
    ASKED[what].fetch_add(1, Relaxed);
    answer
}

/// Quanto custou perguntar, em média, para o log.
pub fn summary() -> String {
    let [loading, menu] = [0, 1].map(|i| {
        let asked = ASKED[i].load(Relaxed);
        let each = SPENT[i].load(Relaxed) as f64 / 1000.0 / asked.max(1) as f64;
        format!("{asked} perguntas de {each:.0} µs")
    });
    format!("carregamento: {loading}; menu: {menu}")
}

pub fn stop() {
    WATCHING.store(false, SeqCst);
    LOADING.store(false, SeqCst);
    set(false, "");
}

/// Entre os motivos por que o jogo não salva agora está a tela de carregamento.
fn loading(inside: &Inside) -> Result<bool, String> {
    let reply = inside.call_static("ScriptGameInstance", "IsSavingLocked", &[])?;
    let locks = reply.outs.first().ok_or("sem a lista de motivos")?;
    Ok(locks.items().iter().any(|lock| {
        let reason = inside.field(lock, "reason").ok();
        reason.and_then(|r| inside.enum_name(&r)).as_deref() == Some("LoadingScreen")
    }))
}

fn set(open: bool, why: &'static str) {
    OPEN.store(open, Release);
    let still = open || on_loading_screen();
    wide::pause(still);
    let why = if open { why } else { "carregando" };
    mb_cyberpunk_camera::rest(still, why);
}

pub fn open() -> bool {
    OPEN.load(Acquire) || on_loading_screen()
}

pub fn on_loading_screen() -> bool {
    LOADING.load(Acquire)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn um_quadro_sem_jogador_nao_vira_menu() {
        let (mut l, t) = (Lasting::default(), Instant::now());
        let ms = |n| t + Duration::from_millis(n);
        assert!(!l.step(true, ms(0)) && !l.step(false, ms(20)));
        // A conta recomeça a cada "não".
        assert!(!l.step(true, ms(100)) && !l.step(true, ms(150)));
        assert!(l.step(true, ms(160)) && !l.step(false, ms(170)));
    }
}

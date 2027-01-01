//! O que o jogo tem na tela: uma cena dele, a tela de carregamento, ou o HUD desligado nas opções. Nessas horas os nossos avisos e a vida dos
//! amigos também saem da frente.

use std::time::{Duration, Instant};

use mb_loader::memory::{Memory, ProcessMemory, module_base};

use crate::objects;

/// Quem toca as cenas, e nele a de agora: o primeiro bit diz se há uma. É o que o próprio jogo pergunta (`0xCE2790`).
const SCENES: u64 = 0x479_1248;
const SCENE: u64 = 0x08;
const SCENE_NOW: u64 = 0x154;
/// Quem cuida da tela de carregamento, e nele se o mundo rodou no último quadro. Com a pessoa já criada e o mundo parado, a tela é a de carregamento;
/// sem a pessoa, pode ser o menu.
const LOADING: u64 = 0x478_84A8;
const RUNS: u64 = 0x4D;
/// Quem cuida dos menus (`MenuMan`), e nele se há um aberto.
const MENUS: u64 = 0x476_3258;
const MENU_OPEN: u64 = 0x54;
/// As opções da pessoa, a partir do progresso dela, e a do HUD: 0 = desligado.
const OPTIONS: u64 = 0x58;
const HUD: u64 = 0x11;

fn busy<M: Memory>(m: &M, [scenes, loading]: [u64; 2], data: Option<u64>, someone: bool) -> bool {
    let byte = |at: u64| m.array::<1>(at).map(|[b]| b);
    let scene = m.ptr(scenes).and_then(|s| m.ptr(s + SCENE));
    let scene = scene.and_then(|s| m.u32(s + SCENE_NOW));
    let runs = m.ptr(loading).and_then(|l| byte(l + RUNS));
    let options = data.and_then(|d| m.ptr(d + OPTIONS));
    let hud = options.and_then(|o| byte(o + HUD));
    scene.is_some_and(|s| s & 1 != 0) || someone && runs == Some(0) || hud == Some(0)
}

/// `someone` = a pessoa já existe no mundo.
pub fn is_busy(someone: bool) -> bool {
    busy(
        &ProcessMemory,
        [SCENES, LOADING].map(|at| module_base() + at),
        objects::get(objects::GAME_DATA),
        someone,
    )
}

/// A imagem é do jogo: uma cena dele, ou o carregamento. O HUD desligado não conta.
pub fn is_shown_by_the_game() -> bool {
    let at = [SCENES, LOADING].map(|at| module_base() + at);
    busy(&ProcessMemory, at, None, true)
}

fn menu<M: Memory>(m: &M, menus: u64) -> bool {
    let open = m.ptr(menus).and_then(|all| m.u32(all + MENU_OPEN));
    open.is_some_and(|n| n != 0)
}

/// O jogo já criou os menus: a tela do título vem em seguida.
pub fn has_menus() -> bool {
    ProcessMemory.ptr(module_base() + MENUS).is_some()
}

/// Há um menu do jogo aberto por cima do mundo?
pub fn has_menu() -> bool {
    menu(&ProcessMemory, module_base() + MENUS)
}

/// A tela de carregamento ainda se apaga por um instante depois que o mundo já roda.
const FADES: Duration = Duration::from_secs(2);

/// Sai da frente na hora, e só volta quando o jogo está livre há um tempo.
#[derive(Default)]
pub struct Busy(Option<Instant>);

impl Busy {
    pub fn see(&mut self, busy: bool, now: Instant) -> bool {
        if busy {
            self.0 = Some(now);
        }
        self.0.is_some_and(|last| now - last < FADES)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_loader::fake::{BASE, Fake};

    #[test]
    fn we_come_back_after_the_screen_fades() {
        let (mut busy, start) = (Busy::default(), Instant::now());
        assert!(!busy.see(false, start), "livre desde o começo");
        assert!(busy.see(true, start));
        assert!(busy.see(false, start + FADES / 2));
        assert!(!busy.see(false, start + FADES));
    }

    #[test]
    fn an_open_menu_is_seen() {
        let m = Fake::new(0x1000);
        assert!(!menu(&m, BASE), "o jogo ainda abrindo");
        m.pointer(BASE, BASE + 0x100);
        assert!(!menu(&m, BASE));
        m.put(BASE + 0x100 + MENU_OPEN, &2u32.to_le_bytes());
        assert!(menu(&m, BASE));
    }

    #[test]
    fn a_scene_the_loading_screen_and_no_hud_keep_us_off() {
        let m = Fake::new(0x1000);
        let at = [BASE, BASE + 8];
        let (scenes, scene) = (BASE + 0x100, BASE + 0x200);
        let (loading, data, options) = (BASE + 0x400, BASE + 0x500, BASE + 0x600);
        assert!(!busy(&m, at, None, false), "o jogo ainda abrindo");
        m.pointer(at[0], scenes);
        m.pointer(scenes + SCENE, scene);
        m.pointer(at[1], loading);
        m.pointer(data + OPTIONS, options);
        m.put(options + HUD, &[1]);
        m.put(loading + RUNS, &[1]);
        let is = |someone| busy(&m, at, Some(data), someone);
        let busy = || is(true);
        assert!(!busy(), "jogando");
        m.number(scene + SCENE_NOW, 0x21);
        assert!(busy(), "uma cena");
        m.number(scene + SCENE_NOW, 0x20);
        assert!(!busy(), "ela acabou");
        m.put(loading + RUNS, &[0]);
        assert!(busy(), "carregando");
        assert!(!is(false), "no menu, os avisos da sala aparecem");
        m.put(loading + RUNS, &[1]);
        m.put(options + HUD, &[0]);
        assert!(busy(), "sem HUD");
    }
}

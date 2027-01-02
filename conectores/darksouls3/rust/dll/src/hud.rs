//! O HUD em VR: o do Kit (`mb_vr_d3d12::wrist`), com a cara do Dark Souls, na palma da mão; e a vida, o vigor e a vida do chefe embaixo da
//! vista quando mudam. O do jogo perde só o que passou para a mão: mensagens, menus e a barra do chefe continuam no painel dele.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use mb_loader::memory::ProcessMemory;
use mb_vr_d3d12::Log;
use mb_vr_d3d12::bars::{Bar, Heed};
use mb_vr_d3d12::style::{Plate, Style};
use mb_vr_d3d12::wrist::{BOARD, Board, Cell, Layout, Look, Patch, Slate, replaced};

use crate::world::{self, Being, Carried};
use crate::{objects, pad, person, screen, texts, vr};

const LIFE: [u8; 3] = [0x9c, 0x2a, 0x22];
const FOCUS: [u8; 3] = [0x2c, 0x4c, 0x9a];
const STAMINA: [u8; 3] = [0x3e, 0x7c, 0x3a];

/// Metal gasto, fundo quase preto e letra serifada.
const STYLE: Style = Style {
    letter: "Palatino Linotype",
    ink: [0xe6, 0xdc, 0xc4],
    soft: [0x9c, 0x90, 0x78],
    edge: [0x8a, 0x78, 0x54],
    picked: [0xd8, 0xa8, 0x48],
    empty: [0x3c, 0x36, 0x2c],
    place: [0xc8, 0xb0, 0x80],
    life: [LIFE, LIFE, [0xd0, 0x3c, 0x2c]],
    plate: Some(Plate {
        back: [0x12, 0x10, 0x0d],
        metal: [0x8a, 0x78, 0x54],
        worn: 45,
        thick: 16,
    }),
};

static HAND: Slate = Slate::styled(STYLE);
pub static UNDER: Slate = Slate::styled(STYLE);

/// O que sai do HUD do jogo: as três barras, a cruz dos itens e as almas.
static PATCHES: [Patch; 4] = [
    BOARD,
    replaced("bars", [0.02, 0.03, 0.46, 0.11]),
    replaced("cross", [0.02, 0.585, 0.235, 0.41]),
    replaced("souls", [0.8, 0.88, 0.19, 0.1]),
];

static ON_HAND: Layout = Layout {
    patches: &PATCHES,
    look: Look::Hologram,
    tapped,
    strip: Some(&HAND),
    hidden: || None,
};

/// A pessoa prefere o HUD sempre na tela: lá já há tudo.
static ON_SCREEN: AtomicBool = AtomicBool::new(false);

pub fn stay_on_screen(stay: bool) {
    ON_SCREEN.store(stay, Relaxed);
}

/// Com um menu do jogo aberto, o painel dele fica inteiro.
pub fn layout() -> Option<&'static Layout> {
    (vr::in_the_eyes() && !screen::has_menu()).then_some(&ON_HAND)
}

pub fn start(log: &Log) {
    for slate in [&HAND, &UNDER] {
        if let Err(e) = slate.start(log.clone()) {
            log.line(format!("sem o HUD na mão: {e}"));
        }
    }
}

/// Um toque é o lado do direcional que troca aquilo no jogo.
fn tapped(does: &'static str) {
    let button = match does {
        "cell.0" => pad::NEXT_SPELL,
        "cell.1" => pad::NEXT_ITEM,
        "cell.2" => pad::NEXT[0],
        "cell.3" => pad::NEXT[1],
        _ => return,
    };
    pad::press(button, None, pad::TAP);
}

fn part([now, most]: [i32; 2]) -> f32 {
    now.max(0) as f32 / most.max(1) as f32
}

fn bar(name: &str, value: [i32; 2], color: [u8; 3]) -> Bar {
    Bar {
        name: name.into(),
        part: part(value),
        value: Some(value),
        color,
    }
}

/// O número como se lê: 12 480.
fn spaced(n: i32) -> String {
    let digits = n.max(0).to_string();
    let first = digits.len() % 3;
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && i % 3 == first {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// O time dos chefes e dos inimigos fortes.
const STRONG: u32 = 7;
/// Um chefe mais longe que isto não é a luta da pessoa.
const ARENA_M: f32 = 60.0;

/// Para quem testa: o time que conta como chefe.
#[cfg(debug_assertions)]
pub static TEAM: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(STRONG);

/// O chefe que luta com a pessoa: o de mais vida.
fn boss<'a>(me: &Being, all: &'a [Being]) -> Option<&'a Being> {
    #[cfg(not(debug_assertions))]
    let strong = STRONG;
    #[cfg(debug_assertions)]
    let strong = TEAM.load(Relaxed);
    all.iter()
        .filter(|b| !b.player && b.team == strong && b.alert == Some(true))
        .filter(|b| b.health[0] > 0 && world::distance(b.position, me.position) < ARENA_M)
        .max_by_key(|b| b.health[1])
}

/// De quanto em quanto tempo reler o que há nas mãos e na mochila.
const SLOW: Duration = Duration::from_millis(200);

struct State {
    heed: Heed,
    names: HashMap<(u64, u32), Option<String>>,
    looked: Option<Instant>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

impl State {
    fn name(&mut self, kinds: [u64; 3], id: u32) -> Option<String> {
        let known = self.names.get(&(kinds[0], id)).cloned();
        known.unwrap_or_else(|| {
            let name = texts::find(&ProcessMemory, objects::get(objects::TEXTS)?, kinds, id);
            self.names.insert((kinds[0], id), name.clone());
            name
        })
    }

    fn board(&mut self, me: &Being, carried: &Carried) -> Board {
        let hand = |state: &mut Self, hand: usize, kind: &str| {
            let code = carried.hands[hand];
            let name = if world::is_bare(code) {
                "Mão vazia".into()
            } else {
                // A melhoria está nos dois últimos algarismos, e não tem nome próprio.
                let (plus, base) = (code % 100, code - code % 100);
                let name = state.name(texts::WEAPONS, base)?;
                match plus {
                    0 => name,
                    n => format!("{name} +{n}"),
                }
            };
            Some(Cell {
                kind: kind.into(),
                name,
                count: None,
            })
        };
        let spell = (carried.sheet)
            .and_then(|at| person::spell(&ProcessMemory, at))
            .and_then(|id| self.name(texts::SPELLS, id));
        let item = carried.item.and_then(|(id, count)| {
            Some(Cell {
                kind: "Item".into(),
                name: self.name(texts::GOODS, id)?,
                count: Some(count),
            })
        });
        Board {
            bars: vec![
                bar("Vida", me.health, LIFE),
                bar("Foco", me.focus, FOCUS),
                bar("Vigor", me.stamina, STAMINA),
            ],
            cells: [
                spell.map(|name| Cell {
                    kind: "Feitiço".into(),
                    name,
                    count: None,
                }),
                item,
                hand(self, 0, "Esquerda"),
                hand(self, 1, "Direita"),
            ],
            purse: Some(("Almas".into(), spaced(carried.souls))),
        }
    }
}

/// A cada leitura, fora do quadro do jogo. O primeiro é a pessoa.
pub fn see(all: &[Being]) {
    let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(me) = all.first().filter(|me| me.player && vr::in_the_eyes()) else {
        if state.take().is_some() {
            UNDER.wipe();
        }
        return;
    };
    let state = state.get_or_insert_with(|| State {
        heed: Heed::default(),
        names: HashMap::new(),
        looked: None,
    });
    let now = Instant::now();
    let plain = |value, color| Bar {
        name: String::new(),
        value: None,
        ..bar("", value, color)
    };
    let mut bars = Vec::new();
    if let Some(b) = boss(me, all) {
        let name = if b.name.is_empty() { "Chefe" } else { &b.name };
        let bar = Bar {
            value: None,
            ..bar(name, b.health, LIFE)
        };
        bars.push(("boss", bar, true));
    }
    bars.push(("life", plain(me.health, LIFE), false));
    bars.push(("stamina", plain(me.stamina, STAMINA), false));
    let shown = state.heed.step(now, bars);
    let free = !ON_SCREEN.load(Relaxed) && !screen::has_menu();
    UNDER.write_under(if free { shown } else { Vec::new() });
    if state.looked.is_some_and(|at| now - at < SLOW) {
        return;
    }
    state.looked = Some(now);
    if let Some(carried) = world::carried(&ProcessMemory, me) {
        let board = state.board(me, &carried);
        HAND.write_board(board);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn souls_read_in_groups_of_three() {
        let all = [0, 7, 950, 1_000, 12_480, 1_234_567].map(spaced);
        assert_eq!(all, ["0", "7", "950", "1 000", "12 480", "1 234 567"]);
    }
}

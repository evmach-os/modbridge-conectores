//! As partes do corpo com vida própria: os ovos da Grande Madeira Apodrecida, as pulseiras do Wolnir, os braços do Yhorm. O jogo as guarda à
//! parte da vida do chefe, e cada uma quebra quando a dela acaba. A sala só dividia a vida inteira, e cada pessoa tinha de quebrar tudo no
//! jogo dela. Aqui o que uma pessoa tira de uma parte sai também no jogo dos outros, e é o roteiro do próprio jogo que a quebra.
//!
//! Vale para qualquer chefe e inimigo que o jogo monte assim (`conectores/darksouls3/docs/MARCAS.md`). Viaja como as alavancas
//! (`Engine::switches`): cada décimo já tirado de uma parte é um número que liga.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};

use mb_loader::memory::{Memory, ProcessMemory, module_base};

use crate::awake::hook;

/// Quem guarda os roteiros do mapa, e nele o controle das partes, conferido pela tabela da classe `SprjEventPartsDamageCtrl`.
const EVENTS: u64 = 0x475_2F80;
const CONTROL: u64 = 0x20;
const CONTROL_TABLE: u64 = 0x278_E168;
const FIRST: u64 = 0x08;
const MOST: u64 = 0x28;
// Uma parte: a vida que o roteiro lhe deu, a cheia (já com o ajuste do número de pessoas), a de agora, o número dela e de quem é.
const GIVEN: u64 = 0x00;
const FULL: u64 = 0x04;
const LEFT: u64 = 0x08;
const NUMBER: u64 = 0x0C;
const OWNER: u64 = 0x10;
/// Com mais vida que isto ela não é de quebrar: o jogo usa 9999 e 999999 para as que só mudam o dano.
const UNBREAKABLE: i32 = 9_000;

/// O golpe numa parte: a parte, o dano, e se a proteção dela conta. Devolve o dano que passou.
const HURT: u64 = 0x46_82A0;
const HURT_CODE: [u8; 16] = [
    0x48, 0x89, 0x5C, 0x24, 0x08, 0x57, 0x48, 0x83, 0xEC, 0x60, 0x80, 0xB9, 0x15, 0x01, 0x00, 0x00,
];
type Hurt = unsafe extern "C" fn(u64, f32, u8) -> f32;

/// Em quantos pedaços a vida de uma parte é contada à sala.
const STEPS: u32 = 10;
const NUMBERS: u32 = 64;
const EACH: u32 = STEPS * NUMBERS;
/// Os personagens dos mapas que têm número: 3000000 (Muralha Alta) a 5110000 e pouco (Cidade Anelada).
const OWNERS: std::ops::Range<u32> = 3_000_000..5_200_000;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Part {
    at: u64,
    owner: u32,
    number: u32,
    full: i32,
    left: i32,
}

impl Part {
    /// Quantos décimos já se foram.
    fn gone(&self) -> u32 {
        let lost = i64::from(self.full - self.left.clamp(0, self.full));
        (lost * i64::from(STEPS) / i64::from(self.full)) as u32
    }

    /// A vida que resta com tantos décimos a menos, se for menor que a de agora.
    fn lowered(&self, gone: u32) -> Option<i32> {
        let stays = i64::from(self.full) * i64::from(STEPS.saturating_sub(gone));
        let left = (stays / i64::from(STEPS)) as i32;
        (left < self.left).then_some(left)
    }
}

/// O que um amigo já tirou de partes que aqui ainda não existem: a luta daqui não começou.
static WAITING: Mutex<Option<HashMap<(u32, u32), u32>>> = Mutex::new(None);

fn waiting<T>(f: impl FnOnce(&mut HashMap<(u32, u32), u32>) -> T) -> T {
    let mut all = WAITING.lock().unwrap_or_else(PoisonError::into_inner);
    f(all.get_or_insert_default())
}

fn id(owner: u32, number: u32, step: u32) -> u32 {
    owner * EACH + number * STEPS + step
}

/// De quem, qual parte, e quantos décimos a menos.
fn what(id: u32) -> Option<(u32, u32, u32)> {
    let inside = id % EACH;
    let owner = id / EACH;
    OWNERS
        .contains(&owner)
        .then_some((owner, inside / STEPS, inside % STEPS + 1))
}

/// Este número da sala é de uma parte?
pub fn is_one(id: u32) -> bool {
    what(id).is_some()
}

/// Uma parte que se quebra.
fn part<M: Memory>(m: &M, at: u64) -> Option<Part> {
    let number = |from: u64| m.u32(at + from);
    let (given, full) = (number(GIVEN)? as i32, number(FULL)? as i32);
    let part = Part {
        at,
        owner: number(OWNER)?,
        number: number(NUMBER)?,
        full,
        left: number(LEFT)? as i32,
    };
    let fine = (1..UNBREAKABLE).contains(&given) && full > 0;
    (fine && OWNERS.contains(&part.owner) && part.number < NUMBERS).then_some(part)
}

fn read<M: Memory>(m: &M, base: u64) -> Vec<Part> {
    let control = m
        .ptr(base.wrapping_add(EVENTS))
        .and_then(|e| m.ptr(e + CONTROL));
    let ours = |c: &u64| m.u64(*c) == Some(base.wrapping_add(CONTROL_TABLE));
    let Some(control) = control.filter(ours) else {
        return Vec::new();
    };
    let one = |n: u64| part(m, m.ptr(control + FIRST + n * 8)?);
    (0..MOST).filter_map(one).collect()
}

fn sides(parts: &[Part]) -> Vec<(u32, bool)> {
    let steps = parts.iter().flat_map(|p| {
        let gone = p.gone();
        (0..STEPS).map(move |step| (id(p.owner, p.number, step), step < gone))
    });
    steps.collect()
}

/// As que um golpe daqui acabou de quebrar, e se a sala já soube. O roteiro refaz a parte no mesmo quadro (inteira, ou sem quebrar mais), e a
/// leitura seguinte já não a veria quebrada.
static BROKEN: Mutex<Vec<(Part, bool)>> = Mutex::new(Vec::new());

/// Quebradas primeiro; uma vez contada, vale a que o roteiro pôs no lugar, se houver.
fn with_broken(mut parts: Vec<Part>, broken: &mut Vec<(Part, bool)>) -> Vec<Part> {
    let same = |a: &Part, b: &Part| (a.owner, a.number) == (b.owner, b.number);
    broken.retain(|(b, told)| !*told || !parts.iter().any(|p| same(p, b)));
    for (b, told) in broken {
        parts.retain(|p| !same(p, b));
        parts.push(*b);
        *told = true;
    }
    parts
}

/// Cada décimo de cada parte que o jogo tem agora, e se já se foi.
pub fn now() -> Vec<(u32, bool)> {
    let mut broken = BROKEN.lock().unwrap_or_else(PoisonError::into_inner);
    let parts = read(&ProcessMemory, module_base());
    sides(&with_broken(parts, &mut broken))
}

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn hurt(at: u64, damage: f32, guarded: u8) -> f32 {
    let before = part(&ProcessMemory, at).filter(|p| p.left > 0);
    // SAFETY: a função do próprio jogo, com os argumentos dela.
    let done =
        unsafe { std::mem::transmute::<usize, Hurt>(ORIGINAL.load(Acquire))(at, damage, guarded) };
    let after = before.and_then(|_| part(&ProcessMemory, at));
    if let Some(p) = after.filter(|p| p.left <= 0) {
        tracing::info!("parte {} de {}: quebrou aqui", p.number, p.owner);
        let mut broken = BROKEN.lock().unwrap_or_else(PoisonError::into_inner);
        broken.retain(|(b, _)| (b.owner, b.number) != (p.owner, p.number));
        broken.push((p, false));
    }
    done
}

/// Uma vez.
pub fn start() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        hook(
            module_base() + HURT,
            HURT_CODE,
            hurt as Hurt as usize,
            &ORIGINAL,
        );
    });
}

/// O jogo está carregando: a luta recomeça inteira.
pub fn forget() {
    waiting(HashMap::clear);
    BROKEN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clear();
}

/// Há algo de um amigo à espera de uma parte que já existe aqui?
pub fn due() -> bool {
    waiting(|all| !all.is_empty())
        && read(&ProcessMemory, module_base())
            .iter()
            .any(|p| waiting(|all| all.contains_key(&(p.owner, p.number))))
}

/// Um amigo tirou isto de uma parte. Desligar é a luta dele que recomeçou: o que ele tinha feito já não conta.
pub fn told(id: u32, on: bool) {
    let Some((owner, number, gone)) = what(id) else {
        return;
    };
    waiting(|all| {
        if on {
            let most = all.entry((owner, number)).or_default();
            *most = gone.max(*most);
        } else {
            all.remove(&(owner, number));
        }
    });
}

/// Tira daqui o que os amigos já tiraram. Só dentro de um quadro do jogo: fora dele, a parte pode deixar de existir no meio.
pub fn settle() {
    for p in read(&ProcessMemory, module_base()) {
        let Some(gone) = waiting(|all| all.remove(&(p.owner, p.number))) else {
            continue;
        };
        if let Some(left) = p.lowered(gone)
            && ProcessMemory.write(p.at + LEFT, &left.to_le_bytes())
        {
            tracing::info!(
                "parte {} de {}: um amigo a feriu, {} -> {left}",
                p.number,
                p.owner,
                p.left
            );
        }
    }
}

/// Só para as provas: cada parte que se quebra, e um golpe nela pelo caminho do jogo.
#[cfg(debug_assertions)]
pub fn listed() -> String {
    format!("{:?}", read(&ProcessMemory, module_base()))
}

#[cfg(debug_assertions)]
pub fn hit(owner: u32, number: u32, damage: f32) -> String {
    let all = read(&ProcessMemory, module_base());
    let Some(p) = all.iter().find(|p| (p.owner, p.number) == (owner, number)) else {
        return "sem essa parte".into();
    };
    // SAFETY: só nas provas: a função do jogo, com uma parte lida agora.
    let done = unsafe {
        std::mem::transmute::<usize, Hurt>((module_base() + HURT) as usize)(p.at, damage, 0)
    };
    format!("{done}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_loader::fake::{BASE, Fake};

    const TREE: u32 = 3_100_800;

    fn egg(left: i32) -> Part {
        Part {
            at: 0,
            owner: TREE,
            number: 9,
            full: 150,
            left,
        }
    }

    #[test]
    fn each_tenth_has_its_own_number() {
        for owner in [3_000_830, TREE, 5_110_800] {
            for (number, step) in [(1, 0), (14, 9), (50, 3)] {
                let id = id(owner, number, step);
                assert_eq!(what(id), Some((owner, number, step + 1)));
            }
        }
        assert!(!is_one(13_100_250), "um elevador");
        assert!(!is_one(63_100_251), "uma porta");
    }

    #[test]
    fn what_a_friend_took_only_lowers() {
        assert_eq!((egg(150).gone(), egg(75).gone()), (0, 5));
        assert_eq!((egg(1).gone(), egg(-30).gone()), (9, 10));
        assert_eq!(egg(150).lowered(4), Some(90));
        assert_eq!(egg(60).lowered(4), None, "aqui ela já perdeu mais");
        assert_eq!(egg(10).lowered(10), Some(0), "quebra");
        let on = sides(&[egg(75)]).iter().filter(|(_, on)| *on).count();
        assert_eq!(on, 5);
    }

    #[test]
    fn what_broke_is_told_once_even_if_already_remade() {
        let mut broken = vec![(egg(0), false)];
        let gone = |parts: Vec<Part>| parts.iter().map(Part::gone).collect::<Vec<_>>();
        assert_eq!(gone(with_broken(vec![egg(150)], &mut broken)), [10]);
        assert_eq!(gone(with_broken(vec![egg(150)], &mut broken)), [0]);
        // A que não volta a quebrar continua contada como quebrada.
        let mut broken = vec![(egg(0), false)];
        for _ in 0..3 {
            assert_eq!(gone(with_broken(vec![], &mut broken)), [10]);
        }
    }

    #[test]
    fn only_what_breaks_is_read() {
        let m = Fake::new(0x8000);
        // O executável de mentira começa de modo que a variável caia dentro da memória.
        let base = BASE.wrapping_sub(EVENTS);
        let (events, control) = (BASE + 0x100, BASE + 0x200);
        m.pointer(BASE, events);
        m.pointer(events + CONTROL, control);
        let put = |n: u64, life: i32| {
            let at = BASE + 0x1000 + n * 0x200;
            m.pointer(control + FIRST + n * 8, at);
            for (to, v) in [(GIVEN, life), (FULL, life), (LEFT, life)] {
                m.number(at + to, v);
            }
            m.number(at + NUMBER, n as i32);
            m.number(at + OWNER, TREE as i32);
        };
        put(1, 780);
        put(3, 999_999);
        assert!(read(&m, base).is_empty(), "outra classe");
        m.pointer(control, base.wrapping_add(CONTROL_TABLE));
        let all = read(&m, base);
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].number, all[0].full), (1, 780));
    }

    #[test]
    fn a_new_fight_starts_whole() {
        told(id(TREE, 9, 2), true);
        told(id(TREE, 9, 1), true);
        assert_eq!(waiting(|all| all.get(&(TREE, 9)).copied()), Some(3));
        told(id(TREE, 9, 2), false);
        assert_eq!(waiting(|all| all.len()), 0);
    }
}

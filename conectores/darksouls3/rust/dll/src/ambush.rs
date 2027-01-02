//! As emboscadas do mapa: o inimigo ajoelhado, deitado ou escondido que só acorda quando a pessoa chega perto. Quem o acorda é um roteiro do
//! jogo, que procura a pessoa pelo número dela; aqui, nesses roteiros e só neles, um amigo vale como a pessoa. Os do dragão da Muralha Alta também:
//! ele pousa e cospe fogo conforme onde a pessoa está, e com isto faz o mesmo nos dois jogos.
//!
//! Os outros roteiros (chefes, névoas, elevadores, conversas) continuam olhando só para a pessoa: um amigo não começa nada sozinho no
//! mundo dela por andar numa área.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::sync::Once;
use std::sync::atomic::{AtomicUsize, Ordering::*};
use std::time::{Duration, Instant};

use mb_loader::memory::{Memory, ProcessMemory, f32_at, module_base, peek, poke, u32_at, u64_at};

use crate::awake::hook;
use crate::{objects, spent, world};

/// Onde o jogo avalia um roteiro a cada quadro, e o número do roteiro.
const RUN: u64 = 0x45_68F0;
const RUN_CODE: [u8; 16] = [
    0x48, 0x89, 0x54, 0x24, 0x10, 0x53, 0x55, 0x48, 0x83, 0xEC, 0x68, 0x8B, 0x41, 0x28, 0x48, 0x8B,
];
const SCRIPT: u64 = 0x28;
/// Os roteiros comuns de emboscada, iguais em todos os mapas.
const AMBUSHES: RangeInclusive<u32> = 20_005_100..=20_005_299;
/// Os do dragão (entidade 3000850): pousar, e o fogo de cada parte da muralha. O `13005481`, que o manda embora e dá o prêmio, só olha a vida dele.
const DRAGON: RangeInclusive<u32> = 13_005_480..=13_005_494;
/// O que um roteiro que só acorda inimigos pode fazer, em qualquer mapa: tocar uma animação (e o ajuste dela), ligar a inteligência, mandá-la decidir de novo, pôr
/// e tirar efeitos, a gravidade e a colisão. Um de chefe, névoa, porta, elevador ou conversa sempre faz mais do que isto.
const WAKING: [(u32, u32); 8] = [
    (2003, 18),
    (2003, 75),
    (2004, 1),
    (2004, 8),
    (2004, 10),
    (2004, 20),
    (2004, 21),
    (2004, 31),
];
/// E uma destas ele faz: ligar a inteligência, ou mandá-la decidir de novo.
const WAKES: [(u32, u32); 2] = [(2004, 1), (2004, 20)];
/// E o que faz, além disso, um que troca um inimigo por outro (o soldado que vira um monstro) ou mostra um que estava escondido: ligar e desligar
/// quem está ali, a barra e as partes dele, a casa, a vida, e as marcas do próprio roteiro.
const SWAPPING: [(u32, u32); 8] = [
    SHOWS,
    (2004, 13),
    (2004, 22),
    (2004, 24),
    (2004, 30),
    (2004, 39),
    (2004, 42),
    (2003, 62),
];
const SHOWS: (u32, u32) = (2004, 5);
const ANIMATES: (u32, u32) = (2003, 18);
/// Os números que cada mapa guarda para o chefe dele: ali um amigo não começa nada.
const BOSSES: RangeInclusive<u32> = 5_800..=5_899;
/// Os grupos abaixo deste são condições, esperas e desvios.
const DEEDS: u32 = 2000;

fn listed(script: u32) -> bool {
    AMBUSHES.contains(&script) || DRAGON.contains(&script)
}

/// Este roteiro só acorda, mostra ou troca inimigos?
fn only_wakes(steps: &[(u32, u32)]) -> bool {
    let mut deeds = steps.iter().filter(|(group, _)| *group >= DEEDS);
    let wakes = steps.iter().any(|s| WAKES.contains(s));
    let swaps = steps.contains(&SHOWS) && steps.contains(&ANIMATES);
    deeds.all(|d| WAKING.contains(d) || SWAPPING.contains(d)) && (wakes || swaps)
}

/// É de um chefe? Os comuns, de vinte milhões em diante, não são de mapa nenhum.
fn of_a_boss(script: u32) -> bool {
    script < 20_000_000 && BOSSES.contains(&(script % 10_000))
}

fn counts_friends<M: Memory>(m: &M, script: u64, number: u32, line: u64) -> bool {
    if listed(number) {
        return true;
    }
    if of_a_boss(number) {
        return false;
    }
    KNOWN.with_borrow_mut(|known| {
        if let Some(wakes) = known.get(&(number, line)) {
            return *wakes;
        }
        // Outro mapa, outros endereços: o que já não se usa sai.
        if known.len() > MANY {
            known.clear();
        }
        let steps = crate::beaten::kinds(m, script, line);
        let wakes = steps.is_some_and(|s| only_wakes(&s));
        known.insert((number, line), wakes);
        wakes
    })
}

/// A função por onde todo roteiro acha um personagem pelo número: ela o mostra a quem confere a condição.
const VISIT: u64 = 0x52_E380;
const VISIT_CODE: [u8; 16] = [
    0x44, 0x8B, 0xCA, 0xB8, 0xAD, 0x8B, 0xDB, 0x68, 0xF7, 0xEA, 0xC1, 0xFA, 0x0C, 0x8B, 0xC2, 0xC1,
];
const PERSON: u32 = 10_000;
/// Na pessoa: a ficha dela para os roteiros. Só tem a tabela, o número e, aqui, de quem é. Um personagem criado a pedido não tem uma.
const CARD: u64 = 0x2090;
const CARD_OWNER: usize = 2;

/// Quem confere "está a tantos metros de": a tabela, se vale ao contrário, o centro e quantos achou.
const NEAR: u64 = 0x27A_39B8;
const NEAR_NOT: usize = 0x0C;
const NEAR_CENTER: usize = 0x10;
const NEAR_FOUND: usize = 0x20;
/// O centro é a pessoa se está a menos disto dela.
const SAME_M: f32 = 1.0;

type Run = unsafe extern "system" fn(usize, usize, usize, usize) -> usize;
type Visit = unsafe extern "system" fn(usize, u32, usize);
type Check = unsafe extern "system" fn(usize, *const [u64; 4]);

static RUN_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static VISIT_ORIGINAL: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// Se cada roteiro, pelo número e pela linha dele no arquivo, só acorda inimigos. Lido uma vez.
    static KNOWN: RefCell<HashMap<(u32, u64), bool>> = RefCell::new(HashMap::new());
    /// O roteiro avaliado agora é uma emboscada.
    static AMBUSH: Cell<bool> = const { Cell::new(false) };
    /// Quem está no mundo, e quando foi lido: uma vez por quadro. São uns cem roteiros seguidos, e cada um procura muitos personagens.
    static ABOUT: RefCell<Option<(Instant, Option<About>)>> = const { RefCell::new(None) };
}

const MANY: usize = 4_000;
/// Menos que um quadro, e mais do que os roteiros de um quadro levam.
const SAME_FRAME: Duration = Duration::from_millis(4);

struct About {
    person: [f32; 3],
    friends: Vec<Friend>,
}

struct Friend {
    /// A ficha da pessoa, com ele no lugar dela.
    card: Option<[u64; 4]>,
    at: Option<[f32; 3]>,
}

fn about<M: Memory>(m: &M, all: u64) -> Option<About> {
    let friends = world::friends(m, all);
    let me = m.ptr(all + world::WORLD_PLAYER)?;
    Some(About {
        person: world::where_is(m, me)?,
        friends: (friends.into_iter())
            .map(|f| Friend {
                card: card(m, me, f),
                at: world::where_is(m, f),
            })
            .collect(),
    })
}

unsafe extern "system" fn run(script: usize, b: usize, c: usize, d: usize) -> usize {
    let time = spent::SCRIPTS.start();
    let mut before = AMBUSH.get();
    if !spent::still() {
        // SAFETY: o jogo vai avaliar este roteiro agora, e começa lendo este mesmo número.
        let which = unsafe { peek::<u32>(script as u64 + SCRIPT) };
        // SAFETY: como acima.
        unsafe { crate::beaten::before(script, which) };
        if which == crate::levers::LATE_SCRIPT {
            // SAFETY: o mesmo roteiro.
            crate::levers::stepped(unsafe { peek::<u32>(script as u64 + crate::beaten::NEXT) });
        }
        // SAFETY: como acima; a linha dele, se não servir, é recusada na leitura.
        let line = unsafe { peek::<u64>(script as u64 + crate::beaten::LINE) };
        let ambush = counts_friends(&ProcessMemory, script as u64, which, line);
        before = AMBUSH.replace(ambush);
    }
    drop(time);
    // SAFETY: gravado antes de o gancho existir; os argumentos são os do jogo.
    let r =
        unsafe { std::mem::transmute::<usize, Run>(RUN_ORIGINAL.load(Acquire))(script, b, c, d) };
    AMBUSH.set(before);
    r
}

/// A ficha da pessoa, com o amigo no lugar dela.
fn card<M: Memory>(m: &M, me: u64, friend: u64) -> Option<[u64; 4]> {
    let from = m.ptr(me + CARD)?;
    let mut card = [0; 4];
    for (i, v) in card.iter_mut().enumerate() {
        *v = u64::from_le_bytes(m.array(from + i as u64 * 8)?);
    }
    if card[CARD_OWNER] != me {
        return None;
    }
    card[CARD_OWNER] = friend;
    Some(card)
}

/// O começo de uma conferência.
const CHECK: usize = 0x24;

/// Esta conferência mede a distância até a pessoa, e ainda não achou ninguém.
fn waits_for_person(check: &[u8; CHECK], near: u64, person: [f32; 3]) -> bool {
    let center: [f32; 3] =
        std::array::from_fn(|i| f32_at(check, NEAR_CENTER + i * 4).unwrap_or(f32::NAN));
    u64_at(check, 0) == Some(near)
        && check[NEAR_NOT] == 0
        && u32_at(check, NEAR_FOUND) == Some(0)
        && world::distance(center, person) <= SAME_M
}

unsafe extern "system" fn visit(people: usize, number: u32, check: usize) {
    // SAFETY: gravado antes de o gancho existir; os argumentos são os do jogo.
    let original = unsafe { std::mem::transmute::<usize, Visit>(VISIT_ORIGINAL.load(Acquire)) };
    // SAFETY: a mesma chamada que o jogo fez.
    unsafe { original(people, number, check) };
    if !AMBUSH.get() {
        return;
    }
    let _time = spent::AMBUSHES.start();
    let near = module_base() + NEAR;
    // SAFETY: o jogo acabou de usar esta conferência, que começa pela tabela dela.
    if number != PERSON && unsafe { peek::<u64>(check as u64) } != near {
        return;
    }
    let m = &ProcessMemory;
    // Fora do lugar enquanto se usa: a conferência é código do jogo e pode voltar aqui.
    let known = ABOUT.take().filter(|(then, _)| then.elapsed() < SAME_FRAME);
    let known = known.unwrap_or_else(|| {
        let all = objects::get(objects::WORLD).and_then(|w| about(m, w));
        (Instant::now(), all)
    });
    if let Some(about) = &known.1 {
        // SAFETY: a mesma chamada que o jogo fez.
        unsafe { show(original, about, near, people, number, check) };
    }
    ABOUT.set(Some(known));
}

/// Mostra os amigos a quem procura a pessoa.
///
/// # Safety
/// Só dentro de [`visit`], com o que o jogo passou a ela.
unsafe fn show(
    original: Visit,
    about: &About,
    near: u64,
    people: usize,
    number: u32,
    check: usize,
) {
    if number == PERSON {
        for card in about.friends.iter().filter_map(|f| f.card.as_ref()) {
            // SAFETY: é assim que o jogo mostra a pessoa a quem confere, e ele acabou de fazer isso com esta conferência; a ficha é igual à
            // dela, só com outro dono, e vale até voltar.
            unsafe {
                let look = peek::<usize>(peek::<u64>(check as u64));
                std::mem::transmute::<usize, Check>(look)(check, card);
            }
        }
        return;
    }
    let center = check as u64 + NEAR_CENTER as u64;
    for at in about.friends.iter().filter_map(|f| f.at) {
        // SAFETY: quem chama já viu que é uma conferência de distância, e o jogo acabou de usá-la.
        let now = unsafe { peek::<[u8; CHECK]>(check as u64) };
        if !waits_for_person(&now, near, about.person) {
            return;
        }
        // SAFETY: o centro é um campo dela, que o jogo mesmo grava; ele volta ao que era.
        unsafe {
            poke(center, at);
            original(people, number, check);
            poke(center, about.person);
        }
    }
}

/// Uma vez; sem amigos no mundo, não muda nada.
pub fn start() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let base = module_base();
        hook(base + RUN, RUN_CODE, run as Run as usize, &RUN_ORIGINAL);
        hook(
            base + VISIT,
            VISIT_CODE,
            visit as Visit as usize,
            &VISIT_ORIGINAL,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_loader::fake::{BASE, Fake};

    #[test]
    fn a_friend_counts_only_where_the_person_would() {
        let (near, me) = (BASE + 0x800, [10.0f32, 0.0, 5.0]);
        let mut check = [0u8; CHECK];
        check[..8].copy_from_slice(&near.to_le_bytes());
        assert!(!waits_for_person(&check, near, me)); // o centro é outra coisa
        for (i, v) in me.iter().enumerate() {
            check[NEAR_CENTER + i * 4..][..4].copy_from_slice(&v.to_le_bytes());
        }
        assert!(waits_for_person(&check, near, me));
        check[NEAR_NOT] = 1;
        assert!(!waits_for_person(&check, near, me)); // "ninguém por perto": o amigo não muda
        check[NEAR_NOT] = 0;
        check[NEAR_FOUND] = 1;
        assert!(!waits_for_person(&check, near, me)); // a pessoa já basta
    }

    #[test]
    fn the_card_of_a_friend_is_the_one_of_the_person() {
        let m = Fake::new(0x4000);
        let (me, friend, at) = (BASE + 0x100, BASE + 0x3000, BASE + 0x2800);
        assert_eq!(card(&m, me, friend), None);
        m.pointer(me + CARD, at);
        m.pointer(at, 7);
        assert_eq!(card(&m, me, friend), None); // não é a ficha dela
        m.pointer(at + 16, me);
        assert_eq!(card(&m, me, friend), Some([7, 0, friend, 0]));
    }

    #[test]
    fn only_what_wakes_enemies_counts_a_friend() {
        assert!(listed(20_005_210) && listed(13_005_485));
        assert!(![20_005_800, 14_005_800].map(listed).contains(&true));
        // Como estão no mapa da Muralha Alta: um que reza, e outro que se levanta para lutar.
        let prayer = [
            (1003, 2),
            (3, 23),
            (3, 3),
            (0, 0),
            (1003, 11),
            (2003, 18),
            (1014, 0),
            (2004, 20),
        ];
        assert!(only_wakes(&prayer));
        assert!(only_wakes(&[(4, 1), (2003, 18), (2004, 1)]));
        // O do Vordt mostra a barra dele, o de um elevador move um objeto, e o de um item só liga uma marca.
        assert!(!only_wakes(&[(3, 2), (2003, 11), (2003, 18), (2004, 1)]));
        assert!(!only_wakes(&[(3, 2), (2003, 18), (2005, 7)]));
        assert!(!only_wakes(&[(3, 2), (2003, 2)]));
        // O 20005417: o soldado da Muralha Alta que vira um monstro.
        let swap = [
            (2004, 22),
            (2004, 24),
            (2004, 5),
            (2004, 39),
            (2004, 10),
            (2004, 30),
            (2003, 18),
            (4, 7),
            (2003, 62),
            (3, 3),
            (2004, 42),
            (2004, 13),
        ];
        assert!(only_wakes(&swap));
        // Só mostrar alguém, ou só uma marca, não basta.
        assert!(!only_wakes(&[(3, 2), (2004, 5)]) && !only_wakes(&[(3, 2), (2003, 62)]));
        assert!(of_a_boss(13_015_830) && !of_a_boss(13_005_501) && !of_a_boss(20_005_830));
        // Um que só anima, sem acordar ninguém.
        assert!(!only_wakes(&[(3, 2), (2003, 18)]));
    }
}

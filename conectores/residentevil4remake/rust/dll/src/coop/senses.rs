//! O que cada inimigo sabe de cada pessoa. De quem joga aqui, vale o que o próprio jogo diz; do amigo, a conta é a do Kit
//! (`mb_coop::Senses`): a distância, a frente do inimigo, as paredes, se está agachado, e os tiros. Num cerco, em que o jogo faz os inimigos
//! saberem sem ver, eles sabem de todos.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use mb_coop::{Nature, Noise, Notice, Walker, Watcher};

/// De quanto em quanto tempo se pergunta ao cenário se uma parede tapa a vista. Os olhos de todos mudam pouco nesse tempo.
const LOOKS: Duration = Duration::from_millis(200);
/// Até onde se ouve um tiro.
const SHOT_M: f32 = 30.0;
/// A altura dos olhos do inimigo, e a do peito de quem está de pé e agachado.
const EYES: f32 = 1.5;
const CHEST: [f32; 2] = [1.3, 0.7];

/// Distraído, ele não enxerga um amigo tão longe quanto quem já está na luta.
const CALM: Nature = Nature {
    sees_m: 15.0,
    ..Nature::COMMON
};

#[derive(Default)]
pub struct Senses {
    kit: mb_coop::Senses,
    shots: Vec<Noise>,
    /// Se nada tapava a vista, e quando se perguntou.
    clear: HashMap<(u64, u32), (bool, Instant)>,
    minds: HashMap<u32, Mind>,
    /// Quem joga aqui.
    me: u32,
}

/// O que o jogo disse de um inimigo que já achou alguém, até ele perder todos.
struct Mind {
    /// Achou quem joga aqui: continua a saber, mesmo mandado atrás de um amigo.
    me: bool,
    /// Soube de quem joga aqui sem ver nem ouvir.
    all: bool,
    /// O amigo que o jogo diz que ele achou, e desde quando.
    friend: Option<(u32, Instant)>,
}

/// Um inimigo deste jogo, e o que o jogo diz dele.
pub struct Foe {
    pub id: u32,
    pub at: [f32; 3],
    pub yaw: f32,
    pub boss: bool,
    /// O jogo diz que ele achou o alvo dele, e quem é.
    pub found: Option<u32>,
    /// Soube dele porque o jogo quis, e não por ver ou ouvir.
    pub told: bool,
}

fn nature(foe: &Foe) -> Nature {
    match (foe.boss, foe.found) {
        (true, _) => Nature::BOSS,
        (_, Some(_)) => Nature::COMMON,
        _ => CALM,
    }
}

impl Senses {
    /// Alguém atirou.
    pub fn shot(&mut self, by: u32, at: [f32; 3]) {
        self.shots.push(Noise {
            by,
            at,
            reach_m: SHOT_M,
        });
    }

    /// `wall` diz se há uma parede entre os dois pontos.
    pub fn step(
        &mut self,
        foes: &[Foe],
        people: &[Walker],
        me: u32,
        wall: impl Fn([f32; 3], [f32; 3]) -> bool,
        now: Instant,
    ) {
        self.minds
            .retain(|id, _| foes.iter().any(|f| f.id == *id && f.found.is_some()));
        for foe in foes {
            let Some(found) = foe.found else { continue };
            let mind = self.minds.entry(foe.id).or_insert(Mind {
                me: false,
                all: false,
                friend: None,
            });
            if found == me {
                mind.me = true;
                mind.all |= foe.told;
            } else if mind.friend.is_none_or(|(id, _)| id != found) {
                mind.friend = Some((found, now));
            }
        }
        self.me = me;
        let watchers: Vec<_> = (foes.iter())
            .map(|f| Watcher {
                id: f.id.into(),
                at: f.at,
                yaw: f.yaw,
                nature: nature(f),
            })
            .collect();
        let old = &mut self.clear;
        old.retain(|_, (_, at)| now.saturating_duration_since(*at) < LOOKS);
        let clear = |foe: u64, person: u32| {
            let ask = || {
                let foe = watchers.iter().find(|w| w.id == foe)?;
                let person = people.iter().find(|p| p.id == person)?;
                let up = |[x, y, z]: [f32; 3], by: f32| [x, y + by, z];
                let chest = CHEST[usize::from(person.crouched)];
                Some(!wall(up(foe.at, EYES), up(person.at, chest)))
            };
            let known = old.entry((foe, person));
            known.or_insert_with(|| (ask().unwrap_or(true), now)).0
        };
        let shots = std::mem::take(&mut self.shots);
        self.kit.step(&watchers, people, &shots, clear, now);
    }

    /// O que a escolha do alvo precisa saber; vazio = ele não sabe desta pessoa. O amigo de quem o jogo o avisou é esquecido, se ele não
    /// o vir.
    pub fn notice(&self, foe: &Foe, person: u32, now: Instant) -> Option<Notice> {
        let recent = |at: Instant| now.saturating_duration_since(at) < nature(foe).forgets;
        let knows = |m: &Mind| {
            let friend = m.friend.is_some_and(|(id, at)| id == person && recent(at));
            m.all || (m.me && person == self.me) || friend
        };
        let seen = self.kit.notice(foe.id.into(), person);
        let knows = || foe.boss || self.minds.get(&foe.id).is_some_and(knows);
        seen.or_else(|| knows().then(Notice::default))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: u32 = 1;
    const FRIEND: u32 = 2;
    const BEHIND: [f32; 3] = [0.0, 0.0, -8.0];

    fn foe(found: Option<u32>) -> Foe {
        Foe {
            id: 9,
            at: [0.0; 3],
            yaw: 0.0,
            boss: false,
            found,
            told: false,
        }
    }

    struct Game {
        senses: Senses,
        now: Instant,
    }

    impl Game {
        fn new() -> Self {
            Self {
                senses: Senses::default(),
                now: Instant::now(),
            }
        }

        /// Alguns segundos com o amigo em `at`.
        fn runs(&mut self, seconds: u32, foe: &Foe, at: [f32; 3], wall: bool) {
            let friend = Walker {
                id: FRIEND,
                at,
                crouched: false,
            };
            for _ in 0..seconds * 30 {
                self.now += Duration::from_millis(33);
                let foes = std::slice::from_ref(foe);
                self.senses.step(foes, &[friend], ME, |_, _| wall, self.now);
            }
        }

        fn knows(&self, foe: &Foe, person: u32) -> bool {
            self.senses.notice(foe, person, self.now).is_some()
        }
    }

    #[test]
    fn a_friend_is_noticed_only_when_seen() {
        let calm = foe(None);
        let sees = |at, wall| {
            let mut game = Game::new();
            game.runs(2, &calm, at, wall);
            game.knows(&calm, FRIEND)
        };
        assert!(sees([0.0, 0.0, 8.0], false));
        assert!(!sees([0.0, 0.0, 8.0], true), "atrás da parede");
        assert!(!sees(BEHIND, false), "pelas costas");
        assert!(!sees([0.0, 0.0, 20.0], false), "longe, e ele distraído");
    }

    #[test]
    fn whom_the_game_found_is_known_and_the_hidden_friend_is_not() {
        let mut game = Game::new();
        game.runs(2, &foe(Some(ME)), BEHIND, true);
        assert!(game.knows(&foe(Some(ME)), ME));
        assert!(!game.knows(&foe(Some(ME)), FRIEND));
        // Mandado atrás do amigo, ele ainda sabe de quem joga aqui.
        game.runs(20, &foe(Some(FRIEND)), BEHIND, true);
        assert!(game.knows(&foe(Some(FRIEND)), ME));
        game.runs(1, &foe(None), BEHIND, true);
        assert!(!game.knows(&foe(None), ME));
    }

    #[test]
    fn a_hunted_friend_out_of_sight_is_forgotten() {
        let (mut game, hunts) = (Game::new(), foe(Some(FRIEND)));
        game.runs(2, &hunts, BEHIND, true);
        assert!(game.knows(&hunts, FRIEND));
        game.runs(12, &hunts, BEHIND, true);
        assert!(!game.knows(&hunts, FRIEND));
    }

    #[test]
    fn in_a_siege_everyone_is_known() {
        let mut siege = foe(Some(ME));
        siege.told = true;
        let mut game = Game::new();
        game.runs(1, &siege, BEHIND, true);
        assert!(game.knows(&siege, FRIEND));
    }

    #[test]
    fn a_shot_alone_does_not_give_the_friend_away() {
        let (mut game, calm) = (Game::new(), foe(None));
        game.senses.shot(FRIEND, BEHIND);
        game.runs(1, &calm, BEHIND, false);
        assert!(!game.knows(&calm, FRIEND));
    }

    #[test]
    fn the_scenery_is_asked_now_and_then() {
        let asked = std::cell::Cell::new(0);
        let (mut senses, mut now) = (Senses::default(), Instant::now());
        let friend = Walker {
            id: FRIEND,
            at: [0.0, 0.0, 5.0],
            crouched: false,
        };
        for _ in 0..60 {
            now += Duration::from_millis(33);
            let wall = |_, _| {
                asked.set(asked.get() + 1);
                false
            };
            senses.step(&[foe(None)], &[friend], ME, wall, now);
        }
        assert!((5..=12).contains(&asked.get()), "{}", asked.get());
    }
}

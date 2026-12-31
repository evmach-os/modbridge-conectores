//! Os corpos que outro jogo da sala move: os inimigos e a Ashley de quem hospeda e, no jogo dele, o inimigo que luta com um convidado. O
//! lugar, os movimentos e o ponto em que cada um está são os de lá.
//!
//! O inimigo que luta com a pessoa daqui é emprestado ao jogo daqui ([`Twin::fights`]): agarrar, ferir, cambalear e se soltar só existem
//! inteiros num jogo só. Quando a notícia para de vir, cada um volta a ser do jogo.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use mb_coop::{Lead, Led, Pose, Tempo, Twin};
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{function, some};

use super::moves::{self, Move, Playing};
use crate::link::{Being, Is, Remake};

/// Fora da leitura por este tempo, já não é o mesmo corpo.
const GONE: Duration = Duration::from_secs(120);

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type By = extern "system-unwind" fn(Object, Object, u32) -> Object;
type Real = extern "system-unwind" fn(Object, Object) -> f32;
type SetReal = extern "system-unwind" fn(Object, Object, f32);

/// O ponto e a velocidade do movimento da camada 0.
pub struct Clock {
    updater: Get,
    motion: Get,
    layer: By,
    set_frame: SetReal,
    speed: Real,
}

impl Clock {
    pub fn find(types: &Db) -> Result<Self, String> {
        const LAYER: &str = "via.motion.TreeLayer";
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                updater: function(types, "chainsaw.CharacterContext", "get_BodyUpdater", &[])?,
                motion: function(types, "chainsaw.CharacterBodyUpdater", "get_Motion", &[])?,
                layer: function(types, "via.motion.Motion", "getLayer", &[])?,
                set_frame: function(types, LAYER, "set_Frame", &[])?,
                speed: function(types, LAYER, "get_Speed", &[])?,
            })
        }
    }

    fn of(&self, c: Object, who: Object) -> Option<Object> {
        let motion = some((self.motion)(c, some((self.updater)(c, who))?))?;
        some((self.layer)(c, motion, 0))
    }
}

/// Quantos quadros um movimento anda por segundo, na velocidade 1.
const FRAMES_PER_S: f32 = 60.0;

#[derive(Default)]
struct Foe {
    twin: Twin,
    led: Led,
    wanted: Option<Move>,
    playing: Playing,
    tempo: Option<Tempo>,
    /// O tamanho do movimento da cópia, no quadro passado.
    size: f32,
    /// O que escolhe a mistura do movimento dele lá.
    values: Vec<f32>,
    /// Quando se mexeu nele pela última vez.
    stepped: Option<Instant>,
    /// Está preso a um amigo, neste quadro.
    held: bool,
    /// A inteligência dele está desligada por nós.
    asleep: bool,
    /// Desde quando não é lido.
    unseen: Option<Instant>,
    /// A sala o derrubou e ele continuou com vida: já foi dito no registro.
    stood: bool,
}

/// O que se usa do jogo num quadro.
pub struct Tools<'a> {
    pub moves: &'a moves::Calls,
    pub clock: Option<&'a Clock>,
    pub hurt: &'a super::hurt::Calls,
}

impl Foe {
    /// Volta a ser do jogo.
    fn wake(&mut self, c: Object, who: Object, tools: &Tools) {
        tools.moves.think(c, who, true);
        self.asleep = false;
        self.playing = Playing::default();
    }

    fn copy(&mut self, c: Object, who: Object, tools: &Tools) {
        // Até se saber o que ele faz lá, os movimentos são os daqui.
        let Some(wanted) = self.wanted else { return };
        tools.moves.think(c, who, false);
        self.asleep = true;
        let now = Instant::now();
        let passed = self
            .stepped
            .replace(now)
            .map_or(0.0, |t| (now - t).as_secs_f32());
        // Antes do movimento: ele já começa na mistura certa.
        tools.moves.blend_foe(c, who, &self.values);
        tools.moves.play(c, who, &mut self.playing, &[wanted]);
        let (Some(tempo), Some(clock)) = (self.tempo, tools.clock) else {
            return;
        };
        // O banco dele pode ainda estar carregando: só se mexe no movimento certo.
        let seen = tools.moves.seen(c, who, 1).into_iter().next();
        let same = |now: &Move| (now.bank, now.id) == (wanted.bank, wanted.id);
        let Some(seen) = seen.filter(|s| same(&s.now)) else {
            return;
        };
        let Some(layer) = clock.of(c, who) else {
            return;
        };
        // O jogo reescreve a velocidade a cada quadro, antes de animar: quem acerta a cópia é o quadro.
        let resized = std::mem::replace(&mut self.size, seen.end) != seen.end;
        let own = (clock.speed)(c, layer) * FRAMES_PER_S;
        if let Some(at) = tempo.nudge(seen.frame, seen.end, own, passed, resized) {
            (clock.set_frame)(c, layer, at);
        }
    }
}

#[derive(Default)]
pub struct Foes(HashMap<u32, Foe>);

impl Foes {
    /// O jogo de quem hospeda é que manda neste.
    pub fn knows(&self, id: u32) -> bool {
        self.0.contains_key(&id)
    }

    pub fn guide(&mut self, id: u32, pose: &Pose) {
        let foe = self.0.entry(id).or_default();
        foe.twin.guide(*pose, Instant::now());
    }

    pub fn play(&mut self, id: u32, which: u32) {
        let foe = self.0.entry(id).or_default();
        foe.wanted = Some(moves::from_number(which));
        foe.tempo = None;
    }

    /// O que escolhe a mistura do movimento lá, agora.
    pub fn blend(&mut self, id: u32, values: &[f32]) {
        if let Some(foe) = self.0.get_mut(&id) {
            foe.values.clear();
            foe.values.extend_from_slice(values);
        }
    }

    /// Em que ponto o movimento está lá, agora.
    pub fn tempo(&mut self, id: u32, tempo: Tempo) {
        if let Some(foe) = self.0.get_mut(&id) {
            foe.tempo = Some(tempo);
        }
    }

    /// De quem ele é. `Back` = a sala o soltou.
    pub fn lead(&mut self, id: u32, led: Led) {
        let foe = match led {
            Led::Back => self.0.get_mut(&id),
            _ => Some(self.0.entry(id).or_default()),
        };
        if let Some(foe) = foe {
            foe.led = led;
            foe.twin.lead(led);
        }
    }

    /// O jogo daqui o move, emprestado?
    pub fn leads(&self, id: u32) -> bool {
        self.0.get(&id).is_some_and(|foe| foe.led == Led::Here)
    }

    /// Outro jogo o move agora?
    pub fn follows(&self, id: u32) -> bool {
        (self.0.get(&id)).is_some_and(|foe| foe.led == Led::Away && !foe.held)
    }

    /// Ele luta com a pessoa daqui? Quem ainda não se conhece, não.
    pub fn fights(&self, id: u32) -> bool {
        (self.0.get(&id)).is_some_and(|foe| foe.twin.fights(Instant::now()))
    }

    /// A vida dele mudou por ordem da sala: não é um tiro daqui, e quem morre morre pelo jogo.
    pub fn told(&mut self, id: u32, health: i32) {
        if let Some(foe) = self.0.get_mut(&id) {
            foe.twin.told(health);
        }
    }

    /// A sala o derrubou e ele continua com vida. Verdadeiro = é a primeira vez.
    pub fn stood(&mut self, id: u32) -> bool {
        (self.0.get_mut(&id)).is_none_or(|foe| !std::mem::replace(&mut foe.stood, true))
    }

    /// Neste quadro ele está preso a um amigo: é o jogo daqui que o move, com as ações dele.
    pub fn taken(&mut self, game: &Remake, b: &Being, tools: &Tools) {
        if let Some(foe) = self.0.get_mut(&b.code) {
            if !foe.held || foe.asleep {
                foe.wake(game.context(), b.who, tools);
            }
            foe.held = true;
        }
    }

    /// Ele reage a algo que a pessoa daqui fez sem lhe tirar vida, como aparar.
    pub fn staggers(&mut self, id: u32) {
        if let Some(foe) = self.0.get_mut(&id) {
            foe.twin.staggers(Instant::now());
        }
    }

    /// Um quadro. `me` é quem joga aqui, se estiver de pé; `friends`, onde estão os amigos.
    pub fn step(
        &mut self,
        game: &Remake,
        all: &[Being],
        me: Option<&Being>,
        friends: &[[f32; 3]],
        tools: &Tools,
        put: impl Fn(&Being, &Pose),
    ) {
        let (c, now) = (game.context(), Instant::now());
        self.0.retain(|id, foe| {
            let ours = |b: &&Being| b.code == *id && matches!(b.is, Is::Foe | Is::Partner);
            let Some(b) = all.iter().find(ours) else {
                // Longe daqui ele não é lido; a notícia é que diz se ainda existe. E quem nós paramos ainda tem de acordar.
                let since = *foe.unseen.get_or_insert(now);
                return foe.twin.is_shared(now) || foe.asleep && now - since < GONE;
            };
            foe.unseen = None;
            let ally = b.is == Is::Partner;
            if ally && game.in_scene() {
                // Numa cena, quem a move é a cena.
                foe.twin.lead(Led::Back);
            }
            let life = game.life(b).map_or(0, |l| l[0]);
            if std::mem::take(&mut foe.held) {
                foe.twin.taken(life);
                return true;
            }
            let at = game.place(b).0;
            // Dela, a pessoa daqui nunca é dona.
            let me = me.filter(|_| !ally);
            let mine = me.map(|me| game.place(me).0);
            if foe.led == Led::Here {
                foe.twin.strikes(tools.hurt.attacks(c, b.who), now);
            }
            let lead = foe.twin.step(at, life, mine, friends, now);
            if let Lead::Host(pose) | Lead::React { pose, .. } = &lead
                && foe.twin.strays(at, pose.at, now)
            {
                game.warp(b, pose.at, Some(pose.yaw));
            }
            match lead {
                Lead::Host(pose) => {
                    put(b, &pose);
                    foe.copy(c, b.who, tools);
                }
                Lead::React { pose, now_free } => {
                    if now_free {
                        foe.wake(c, b.who, tools);
                    }
                    put(b, &pose);
                }
                Lead::Here {
                    now_free,
                    now_fights,
                } => {
                    if now_free || foe.asleep {
                        foe.wake(c, b.who, tools);
                    }
                    if let Some(me) = me.filter(|_| now_fights) {
                        game.point_out(b, me);
                    }
                    return life > 0 && foe.twin.is_shared(now);
                }
            }
            true
        });
    }

    /// Fim da sala: todos voltam a ser do jogo.
    pub fn end(&mut self, game: &Remake, all: &[Being], tools: &Tools) {
        for (id, mut foe) in self.0.drain() {
            if let Some(b) = all.iter().find(|b| b.code == id) {
                foe.wake(game.context(), b.who, tools);
            }
        }
    }
}

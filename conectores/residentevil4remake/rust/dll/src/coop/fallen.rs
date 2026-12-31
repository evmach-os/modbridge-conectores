//! Quem morre com amigos na sala: em vez da tela de fim de jogo, a pessoa cai, assiste aos amigos e volta quando a sala deixa. O jogo
//! não tem fogueira: o ponto de volta é onde ele gravou por último, e quem segue vivo chama os caídos ao chegar ao próximo.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use mb_coop::{Gaze, View};
use mb_loader::keys;
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{function, some};
use mb_vr::math::{Pose, Quat, Vec3};
use mb_vr_hands::pad::button;

use super::moves::{self, Playing};
use crate::link::{Being, Remake, yaw};

type GetStatic = extern "system-unwind" fn(Object) -> Object;
type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Number = extern "system-unwind" fn(Object, Object) -> i32;
type Switch = extern "system-unwind" fn(Object, Object, bool);
type Stop = extern "system-unwind" fn(Object, Object, i32, i32);
type Set = extern "system-unwind" fn(Object, Object, i32);

/// Por quanto tempo quem chegou a um ponto de gravação conta como parado nele: a sala pede um tempo para acreditar.
const REST: Duration = Duration::from_secs(4);
/// Mais vida do que qualquer um tem: o jogo para no máximo da pessoa.
const ALL: i32 = 99_999;
/// `chainsaw.CharacterControlIndex.Player_1` e `chainsaw.character.PauseLayer.Self`.
const FIRST_PLAYER: i32 = 0;
const ITSELF: i32 = 1;

/// Para onde a câmera vai enquanto a pessoa assiste.
static WATCH: Mutex<Option<View>> = Mutex::new(None);

/// O lugar e o giro da câmera de quem assiste; `None` = a pessoa está jogando.
pub fn watching() -> Option<Pose> {
    let view = *WATCH.lock().unwrap_or_else(PoisonError::into_inner);
    view.map(|v| facing(&v))
}

fn facing(v: &View) -> Pose {
    let [x, y, z]: [f32; 3] = std::array::from_fn(|i| v.look[i] - v.eye[i]);
    let far = x.hypot(z);
    let up = Quat::from_axis_angle(Vec3::new(1.0, 0.0, 0.0), y.atan2(far));
    // A frente da câmera é -Z.
    let around = Quat::from_yaw((-x).atan2(-z));
    Pose::new(Vec3::new(v.eye[0], v.eye[1], v.eye[2]), around * up)
}

/// Um lugar do mapa num texto: a área, a posição e o giro.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub stage: i32,
    pub at: [f32; 3],
    pub yaw: f32,
}

impl Spot {
    fn write(&self) -> String {
        let [x, y, z] = self.at;
        format!("{}:{x:.2}:{y:.2}:{z:.2}:{:.0}", self.stage, self.yaw)
    }

    /// Vem de outro computador: ou está inteiro, ou não vale.
    fn read(text: &str) -> Option<Self> {
        let (stage, rest) = text.split_once(':')?;
        let all: Option<Vec<f32>> = rest.split(':').map(|n| n.parse().ok()).collect();
        let all: [f32; 4] = all?.try_into().ok()?;
        let fine = all.iter().all(|v| v.is_finite() && v.abs() < 1e5);
        let [x, y, z, yaw] = all;
        let stage = stage.parse().ok().filter(|_| fine)?;
        let at = [x, y, z];
        Some(Self { stage, at, yaw })
    }
}

pub struct Calls {
    points: Get,
    life: Number,
    people: GetStatic,
    stop: Stop,
    heal: Set,
    no_death: Switch,
    invincible: Switch,
    gimmicks: GetStatic,
    saved: Get,
    code: Number,
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        const LIFE: &str = "chainsaw.HitPoint";
        const PEOPLE: &str = "chainsaw.CharacterManager";
        const PLACE: &str = "chainsaw.GimmickManager";
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                points: function(types, "chainsaw.CharacterContext", "get_HitPoint", &[])?,
                life: function(types, LIFE, "get_CurrentHitPoint", &[])?,
                people: function(types, PEOPLE, "get_Instance", &[])?,
                stop: function(types, PEOPLE, "requestOperationStop", &[])?,
                heal: function(types, LIFE, "recovery", &[])?,
                no_death: function(types, LIFE, "set_NoDeath", &[])?,
                invincible: function(types, LIFE, "set_Invincible", &[])?,
                gimmicks: function(types, PLACE, "get_Instance", &[])?,
                saved: function(types, PLACE, "getLastAutoSaveID", &[])?,
                code: function(types, "chainsaw.ContextID", "get_Code", &[])?,
            })
        }
    }

    /// O número do último ponto de gravação.
    fn last_save(&self, c: Object) -> Option<i32> {
        let id = some((self.saved)(c, some((self.gimmicks)(c))?))?;
        Some((self.code)(c, id))
    }
}

#[derive(Default)]
pub struct Fallen {
    hold: bool,
    /// O jogo daqui está com a morte segura.
    held: bool,
    /// Está no chão, esperando.
    pub down: bool,
    /// Quem caiu: se a pessoa carregar outra partida, o personagem é outro.
    who: usize,
    /// Pode voltar: aqui, ou onde caiu.
    back: Option<Option<Spot>>,
    saves: Saves,
    playing: Playing,
}

/// O último ponto de gravação, e onde a pessoa estava quando o jogo passou por ele.
#[derive(Default)]
struct Saves {
    last: Option<i32>,
    home: Option<Spot>,
    since: Option<Instant>,
}

impl Saves {
    fn see(&mut self, code: Option<i32>, here: Spot, now: Instant) {
        let Some(code) = code else { return };
        let first = self.home.is_none();
        let new = self.last.replace(code).is_some_and(|old| old != code);
        if first || new {
            self.home = Some(here);
        }
        if new {
            self.since = Some(now);
        }
    }
}

impl Fallen {
    pub fn hold(&mut self, on: bool) {
        self.hold = on;
    }

    pub fn release(&mut self, place: &str) {
        if self.down {
            self.back = Some(Spot::read(place));
        }
    }

    pub fn home(&self) -> Option<String> {
        self.saves.home.map(|s| s.write())
    }

    pub fn resting(&self) -> Option<String> {
        self.saves.since.filter(|at| at.elapsed() < REST)?;
        self.home()
    }

    /// Outro personagem = outra partida carregada: ninguém está no chão nela.
    fn meet(&mut self, who: usize) {
        if self.down && self.who != who {
            (self.down, self.back) = (false, None);
        }
    }

    /// Um quadro, com quem joga aqui no mundo. `rides` = está num veículo: cai sentado, e o jogo continua a levá-lo.
    pub fn step(
        &mut self,
        game: &Remake,
        calls: &Calls,
        moves: &moves::Calls,
        me: &Being,
        rides: bool,
    ) {
        let c = game.context();
        let Some(points) = some((calls.points)(c, me.who)) else {
            return;
        };
        if self.hold || self.held {
            (calls.no_death)(c, points, self.hold);
            self.held = self.hold;
        }
        let life = (calls.life)(c, points);
        self.meet(me.who.addr());
        if !self.down {
            // Com a morte segura, o golpe que mataria para em 1.
            if self.hold && life <= 1 {
                (self.down, self.who) = (true, me.who.addr());
                self.playing = Playing::default();
                (calls.invincible)(c, points, true);
                // Quem assiste não vê a tela vermelha de quem está por um fio; para a sala ele segue caído.
                (calls.heal)(c, points, ALL);
            } else {
                let (at, turn) = game.place(me);
                let here = Spot {
                    stage: game.stage(),
                    at,
                    yaw: yaw(turn),
                };
                self.saves.see(calls.last_save(c), here, Instant::now());
            }
            return;
        }
        let Some(back) = self.back.take() else {
            if life <= 1 {
                // O mesmo golpe ainda descontou depois da cura.
                (calls.heal)(c, points, ALL);
            }
            // O pedido do jogo para parar os controles vale por um quadro.
            if let Some(people) = some((calls.people)(c)) {
                (calls.stop)(c, people, FIRST_PLAYER, ITSELF);
            }
            if rides {
                return;
            }
            moves.think(c, me.who, false);
            let down = moves::read(moves::DOWN);
            moves.play(c, me.who, &mut self.playing, &down);
            return;
        };
        self.down = false;
        (calls.invincible)(c, points, false);
        (calls.heal)(c, points, ALL);
        moves.think(c, me.who, true);
        if let Some(to) = back.filter(|_| !rides) {
            let area = Some(to.stage).filter(|area| *area > 0);
            #[cfg(debug_assertions)]
            let area = area.filter(|_| !super::without("volta"));
            game.warp_into(me, area, to.at, Some(to.yaw));
        }
    }

    /// Fim da sala: a morte volta a ser a do jogo.
    pub fn end(&mut self, game: &Remake, calls: &Calls, moves: &moves::Calls, me: &Being) {
        let c = game.context();
        if self.down {
            self.back = Some(None);
            self.step(game, calls, moves, me, false);
        }
        if let Some(points) = some((calls.points)(c, me.who)) {
            (calls.no_death)(c, points, false);
        }
        *self = Self::default();
        watch(None);
    }
}

pub fn watch(view: Option<View>) {
    *WATCH.lock().unwrap_or_else(PoisonError::into_inner) = view;
}

/// O analógico direito gira em volta de quem se assiste; X (ou Tab) passa para outro.
pub fn gaze() -> Gaze {
    let pad = crate::pad::now();
    let next = pad.buttons & button::X != 0 || keys::pressed(keys::TAB);
    Gaze::read(pad.right, next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spot_survives_the_trip_and_nonsense_does_not() {
        let spot = Spot {
            stage: 40_510,
            at: [-197.0, 10.03, 85.25],
            yaw: 90.0,
        };
        assert_eq!(Spot::read(&spot.write()), Some(spot));
        for bad in [
            "",
            "40510",
            "40510:1:2:3",
            "a:1:2:3:4",
            "1:NaN:0:0:0",
            "1:9e9:0:0:0",
        ] {
            assert_eq!(Spot::read(bad), None, "{bad}");
        }
    }

    #[test]
    fn one_comes_back_where_the_game_last_saved() {
        let here = |x| Spot {
            stage: 1,
            at: [x, 0.0, 0.0],
            yaw: 0.0,
        };
        let (mut s, now) = (Saves::default(), Instant::now());
        s.see(Some(5), here(1.0), now);
        s.see(Some(5), here(2.0), now);
        assert_eq!((s.home, s.since), (Some(here(1.0)), None), "onde entrou");
        s.see(Some(6), here(9.0), now);
        assert_eq!((s.home, s.since), (Some(here(9.0)), Some(now)));
    }

    #[test]
    fn the_watching_camera_looks_at_the_friend() {
        let view = View {
            eye: [1.0, 3.0, 5.0],
            look: [4.0, 1.0, 9.0],
        };
        let way = facing(&view).rotation.rotate(Vec3::FORWARD);
        let far = (9.0f32 + 4.0 + 16.0).sqrt();
        for (got, want) in [(way.x, 3.0), (way.y, -2.0), (way.z, 4.0)] {
            assert!((got - want / far).abs() < 1e-4, "{way:?}");
        }
    }

    #[test]
    fn release_only_matters_to_who_is_down() {
        let mut f = Fallen::default();
        f.release("1:0:0:0:0");
        assert!(f.back.is_none());
        f.down = true;
        f.release("");
        assert_eq!(f.back, Some(None), "onde caiu");
        f.who = 7;
        f.meet(7);
        assert!(f.down);
        f.meet(8);
        assert!(!f.down && f.back.is_none(), "carregou outra partida");
    }
}

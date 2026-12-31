//! A lanterna de Leon, na mão da pessoa. O jogo só a tem na mão esquerda dele, onde é escuro, e a aponta para onde a câmera de trás olharia.
//! Em VR ela tem lugar na cintura e se pega com qualquer das mãos: a conta é de [`mb_vr_hands::gadget`]. Aqui estão o modelo, a luz e o
//! gatilho que o jogo não vê. Guardada e acesa, ilumina para onde a pessoa olha; com a arma erguida, para onde o cano aponta.

use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::joints::{Joints, Place};
use mb_re_types::list;
use mb_re_types::object::{Four, Slot, function, some};
use mb_vr::math::{Pose, Quat, Vec3};
use mb_vr_hands::gadget::{Did, Gadget, Reach, Seen};
use mb_vr_hands::limb::{between, mix};

use crate::player::Player;

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Is = extern "system-unwind" fn(Object, Object) -> bool;
type SetIs = extern "system-unwind" fn(Object, Object, bool);
type Kind = extern "system-unwind" fn(Object, Object) -> i32;
type Create = extern "system-unwind" fn(Object, Object, i32, bool, bool);
type Destroy = extern "system-unwind" fn(Object, Object, i32);
type GetFour = extern "system-unwind" fn(*mut Four, Object, Object) -> *mut Four;

/// O número dela entre os acessórios (`chainsaw.AccessoryID`), e o de Leon entre os personagens: os outros têm outra luz.
const LAMP: i32 = 1;
const LEON: i32 = 100_000;
/// Em quanto tempo a luz guardada faz a maior parte do caminho até a nova direção, em segundos.
const LAG: f32 = 0.09;
/// Quanto a luz guardada sai à frente da lente: além das mãos, que de tão perto estourariam de branco.
const AHEAD: f32 = 0.4;
/// Quanto a mão se dobra para baixo em volta dela, em graus: a lanterna sai para a frente, e o punho fecha nela.
const BENT: f32 = 45.0;
/// O jogo leva um instante para criá-la ou tirá-la: não pedir a cada quadro.
const EVERY: Duration = Duration::from_millis(700);
/// Fora do mundo (um menu, uma cena), ela só volta a ser do jogo depois disto: abrir a maleta não a faz piscar.
const AWAY: Duration = Duration::from_secs(1);

/// O gatilho desta mão é da lanterna.
static MUTE: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];

pub fn mutes(side: usize) -> bool {
    MUTE[side].load(Relaxed)
}

/// Quanto a mão que a segura se dobra, em radianos.
pub fn bent() -> f32 {
    tuned(0).unwrap_or(BENT).to_radians()
}

/// Como o jogo a prendia, para devolver.
struct Back {
    lamp: usize,
    within: [Place; 2],
}

#[derive(Default)]
struct State {
    gadget: Gadget,
    did: Did,
    /// Onde ela fica no corpo, e onde está a mão que a segura.
    home: Option<Pose>,
    held: Option<Pose>,
    way: Option<(Quat, Instant)>,
    back: Option<Back>,
    asked: Option<Instant>,
    /// Fomos nós que a criamos.
    ours: bool,
    left: Option<Instant>,
}

/// O que ela é neste quadro: a luz, e o modelo que a carrega.
struct Lamp {
    light: Object,
    ray: Object,
    model: Object,
}

pub struct Torch {
    head_updater: Get,
    body_updater: Get,
    light: Get,
    owner: Get,
    transform: Get,
    parent: Get,
    /// Para onde a luz sai, nos eixos do próprio objeto.
    out: GetFour,
    lit: Is,
    set_lit: SetIs,
    /// O facho de poeira: feito para a câmera de trás, de perto dos olhos parece um bastão.
    flash: Get,
    beams: Slot,
    /// O jogo a acenderia aqui?
    dark: Is,
    kind: Kind,
    drawn: Is,
    set_drawn: SetIs,
    /// Quem cuida do que ele leva nas mãos: criar a lanterna aqui não liga nada mais no jogo, nem o que os inimigos veem.
    driver: Get,
    create: Create,
    destroy: Destroy,
    state: Mutex<State>,
}

impl Torch {
    pub fn find(types: &Db) -> Result<Self, String> {
        const BOOL: &[&str] = &["System.Boolean"];
        const PLAYER: &str = "chainsaw.PlayerBaseContext";
        const DRIVER: &str = "chainsaw.CharacterHeadAccessoryDriver";
        const ID: &str = "chainsaw.AccessoryID";
        // SAFETY: as assinaturas são as que o banco diz; o vetor volta pelo endereço.
        unsafe {
            Ok(Self {
                head_updater: function(types, "chainsaw.CharacterContext", "get_HeadUpdater", &[])?,
                body_updater: function(types, "chainsaw.CharacterContext", "get_BodyUpdater", &[])?,
                light: function(types, "chainsaw.PlayerHeadUpdater", "get_IESLight", &[])?,
                owner: function(types, "via.Component", "get_GameObject", &[])?,
                transform: function(types, "via.GameObject", "get_Transform", &[])?,
                parent: function(types, "via.Transform", "get_Parent", &[])?,
                out: function(types, "via.render.IESLight", "get_Direction", &[])?,
                lit: function(types, "via.render.Light", "get_Enabled", &[])?,
                set_lit: function(types, "via.render.Light", "set_Enabled", BOOL)?,
                flash: function(types, "chainsaw.PlayerBodyUpdater", "get_Flashlight", &[])?,
                beams: Slot::of(types, "chainsaw.Flashlight", "_ShaftGameObjectList")?,
                dark: function(types, PLAYER, "get_IsLightArea", &[])?,
                kind: function(types, "chainsaw.CharacterContext", "get_KindID", &[])?,
                drawn: function(types, "via.GameObject", "get_DrawSelf", &[])?,
                set_drawn: function(types, "via.GameObject", "set_DrawSelf", BOOL)?,
                driver: function(
                    types,
                    "chainsaw.CharacterHeadUpdater",
                    "get_AccessoryDriver",
                    &[],
                )?,
                create: function(types, DRIVER, "requestCreate", &[ID, BOOL[0], BOOL[0]])?,
                destroy: function(types, DRIVER, "requestDestroy", &[ID])?,
                state: Mutex::default(),
            })
        }
    }

    fn lamp(&self, player: &Player) -> Option<Lamp> {
        let c = player.context;
        let light = some((self.light)(c, some((self.head_updater)(c, player.who))?))?;
        let ray = some((self.transform)(c, some((self.owner)(c, light))?))?;
        let model = some((self.parent)(c, ray))?;
        Some(Lamp { light, ray, model })
    }

    fn flash(&self, player: &Player) -> Option<Object> {
        let c = player.context;
        some((self.flash)(c, some((self.body_updater)(c, player.who))?))
    }

    fn driver(&self, player: &Player) -> Option<Object> {
        let c = player.context;
        some((self.driver)(c, some((self.head_updater)(c, player.who))?))
    }

    fn dark(&self, player: &Player) -> bool {
        (self.dark)(player.context, player.who)
    }

    fn show(&self, context: Object, object: Object, on: bool) {
        if (self.drawn)(context, object) != on {
            (self.set_drawn)(context, object, on);
        }
    }

    fn beam(&self, player: &Player, on: bool) {
        let beams = self.flash(player).and_then(|f| self.beams.get(f));
        for beam in beams.map_or(Vec::new(), list::objects) {
            self.show(player.context, beam, on);
        }
    }

    /// Uma vez por quadro, antes dos gestos. `home` = o lugar dela no corpo, e até onde a mão alcança; `hands` = onde está cada mão e para
    /// onde aponta, com o lateral, o gatilho, e se está vazia.
    pub fn step(
        &self,
        player: &Player,
        home: (Pose, f32),
        hands: [Option<(Pose, Reach)>; 2],
        acting: bool,
        keep: bool,
    ) -> Did {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let state = &mut *state;
        let now = Instant::now();
        let leon = (self.kind)(player.context, player.who) == LEON;
        let _was = (state.did.hand, state.did.on);
        state.did = state.gadget.step(
            now,
            &Seen {
                place: leon.then_some(home),
                hands: hands.map(|h| h.map(|(_, reach)| reach)),
                wanted: self.dark(player),
                acting,
                keep,
            },
        );
        #[cfg(debug_assertions)]
        if _was != (state.did.hand, state.did.on) {
            crate::carry::note(format!(
                "lanterna: na mão {:?}, acesa {}, escuro {}",
                state.did.hand,
                state.did.on,
                self.dark(player)
            ));
        }
        for (mute, now) in MUTE.iter().zip(state.did.mute) {
            mute.store(now, Relaxed);
        }
        state.home = Some(home.0);
        // Numa animação do corpo inteiro as mãos são do jogo: ela aparece no lugar dela.
        let holds = state.did.hand.filter(|_| !acting);
        state.held = holds.and_then(|side| Some(hands[side]?.0));
        state.left = None;
        if leon
            && self.lamp(player).is_none()
            && state.asked.is_none_or(|t| now - t >= EVERY)
            && let Some(driver) = self.driver(player)
        {
            (self.create)(player.context, driver, LAMP, true, true);
            (state.asked, state.ours) = (Some(now), true);
        }
        state.did
    }

    /// Uma vez por quadro, logo antes do desenho. `way` = para onde a pessoa olha ou mira (a frente é −Z); `visible` = o que está guardado
    /// aparece no corpo.
    pub fn place(&self, joints: &Joints, player: &Player, way: Quat, visible: bool) {
        let c = player.context;
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let state = &mut *state;
        let now = Instant::now();
        let (before, at) = state.way.unwrap_or((way, now));
        let soft = follow(before, way, (now - at).as_secs_f32());
        state.way = Some((soft, now));
        let leon = (self.kind)(c, player.who) == LEON;
        let lamp = self.lamp(player).filter(|_| leon);
        let Some((lamp, at)) = lamp.zip(state.held.or(state.home)) else {
            state.back = None;
            return;
        };
        if (state.back.as_ref()).is_none_or(|b| b.lamp != lamp.model.addr()) {
            let within = [lamp.model, lamp.ray].map(|t| joints.within(c, t));
            state.back = Some(Back {
                lamp: lamp.model.addr(),
                within,
            });
        }
        let Some(back) = &state.back else { return };
        // A frente do modelo é +Z, e a lente fica na ponta dele.
        let turned = Pose::new(
            at.position,
            at.rotation * Quat::from_yaw(std::f32::consts::PI),
        );
        joints.set_whole(c, lamp.model, &whole(turned));
        let object = some((self.owner)(c, lamp.model));
        if let Some(object) = object {
            self.show(c, object, visible || state.held.is_some());
        }
        let on = state.did.on;
        if (self.lit)(c, lamp.light) != on {
            (self.set_lit)(c, lamp.light, on);
        }
        self.beam(player, false);
        let mut out = Four::default();
        (self.out)(&mut out, c, lamp.light);
        let [x, y, z, _] = out.0;
        let Some(out) = Vec3::new(x, y, z).normalized() else {
            return;
        };
        let [x, y, z] = back.within[1].position;
        let lens = turned.transform_point(Vec3::new(x, y, z));
        // Na mão, sem atraso nenhum.
        let (from, way) = match state.held {
            Some(held) => (lens, held.rotation),
            None => (
                lens + soft.rotate(Vec3::FORWARD) * tuned(1).unwrap_or(AHEAD),
                soft,
            ),
        };
        let turn = way * between(out, Vec3::FORWARD);
        joints.set_whole(c, lamp.ray, &whole(Pose::new(from, turn)));
    }

    /// Fora do mundo, ela volta a ser do jogo.
    pub fn stop(&self, joints: &Joints, player: &Player) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let state = &mut *state;
        MUTE.iter().for_each(|m| m.store(false, Relaxed));
        let c = player.context;
        let lamp = self.lamp(player);
        if let Some((back, lamp)) = state.back.take().zip(lamp.as_ref())
            && back.lamp == lamp.model.addr()
        {
            joints.set_within(c, lamp.model, &back.within[0]);
            joints.set_within(c, lamp.ray, &back.within[1]);
            self.beam(player, true);
        }
        if state.left.get_or_insert_with(Instant::now).elapsed() < AWAY {
            return;
        }
        if let Some(lamp) = &lamp {
            if let Some(object) = some((self.owner)(c, lamp.model)) {
                self.show(c, object, true);
            }
            let driver = self
                .driver(player)
                .filter(|_| state.ours && !self.dark(player));
            if let Some(driver) = driver {
                (self.destroy)(c, driver, LAMP);
            } else if !(self.lit)(c, lamp.light) {
                (self.set_lit)(c, lamp.light, true);
            }
        }
        (state.ours, state.asked, state.way) = (false, None, None);
        (state.home, state.held) = (None, None);
    }

    /// Ainda há algo dela a devolver ao jogo?
    pub fn is_ours(&self) -> bool {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.home.is_some() || state.back.is_some()
    }
}

fn whole(at: Pose) -> Place {
    let (p, q) = (at.position, at.rotation.normalized());
    Place {
        position: [p.x, p.y, p.z],
        rotation: [q.x, q.y, q.z, q.w],
    }
}

#[cfg(not(debug_assertions))]
fn tuned(_: usize) -> Option<f32> {
    None
}

/// Só para as provas: outros números, escritos em `lanterna.txt`: a dobra da mão, e quanto a luz sai à frente.
#[cfg(debug_assertions)]
fn tuned(which: usize) -> Option<f32> {
    let said = crate::carry::written("lanterna.txt");
    said.split_whitespace().nth(which)?.parse().ok()
}

/// Vai atrás da direção pedida com um atraso leve, igual em qualquer número de quadros por segundo.
fn follow(from: Quat, to: Quat, dt: f32) -> Quat {
    mix(from, to, 1.0 - (-dt.max(0.0) / LAG).exp())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_light_follows_the_look_softly() {
        let to = Quat::from_yaw(0.6);
        let after = |frames: u32| {
            let dt = 0.18 / frames as f32;
            (0..frames)
                .fold(Quat::IDENTITY, |q, _| follow(q, to, dt))
                .heading()
        };
        assert!(
            follow(Quat::IDENTITY, to, 0.011).heading() < 0.1,
            "não pula"
        );
        assert!((after(13) - after(26)).abs() < 0.01, "72 e 144 por segundo");
        assert!(after(13) > 0.5 && after(13) < 0.6);
        assert!((follow(Quat::IDENTITY, to, 5.0).heading() - 0.6).abs() < 1e-3);
    }

    #[test]
    fn the_beam_leaves_forward_from_any_axis() {
        for out in [
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(0.0, -1.0, 0.0),
            Vec3::FORWARD,
        ] {
            let look = Quat::from_yaw(1.1);
            let beam = (look * between(out, Vec3::FORWARD)).rotate(out);
            assert!(beam.distance(look.rotate(Vec3::FORWARD)) < 1e-4, "{out:?}");
        }
    }
}

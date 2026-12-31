//! As armas guardadas, à vista no corpo de V.
//!
//! O jogo não desenha uma arma guardada. Aqui cada uma é um objeto solto, sem item ([`crate::loose`]): nada entra no inventário nem num
//! encaixe de V. A cada quadro ele vai para o osso que o carrega.
//!
//! Os ossos vêm da pose que o jogo desenha ([`see`]), que é a do quadro anterior, mas contados a partir do corpo: o lugar e o giro de V são
//! os de agora, senão as armas ficariam para trás ao correr.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use mb_cyberpunk_call::{Arg, Held, Inside};
use mb_vr::hands::WORLD;
use mb_vr::math::{Pose, Quat, Vec3};

use crate::body::{Place, Seen};
use crate::loose::Loose;
use crate::worn::{BONES, HOLDS, Kind, hold_of};

/// Mostrar as armas guardadas.
static ON: AtomicBool = AtomicBool::new(false);
static SHOWN: AtomicU32 = AtomicU32::new(0);
static REFUSED: AtomicU32 = AtomicU32::new(0);
/// Quadros em que algo foi levado ao lugar, e o tempo gasto neles, em microssegundos.
static PLACED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// Entre o osso onde a coisa foi posta e onde ele foi desenhado, em milímetros: a soma e o maior.
static LATE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Vale na hora.
pub fn set_on(on: bool) {
    ON.store(on, Relaxed);
}

/// A permissão de pôr algo no jogo. Só [`shows`] a dá, e criar um objeto a exige: com a opção desligada isso não pode acontecer.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Shows(());

pub(crate) fn shows() -> Option<Shows> {
    ON.load(Relaxed).then_some(Shows(()))
}

pub(crate) fn summary() -> String {
    let [frames, spent] = PLACED.each_ref().map(|n| n.load(Relaxed));
    format!(
        "{} coisas à vista no corpo, {} recusadas, {} quadros a {} µs, atraso médio {:.1} mm e maior {} mm",
        SHOWN.load(Relaxed),
        REFUSED.load(Relaxed),
        frames,
        spent / frames.max(1),
        LATE[0].load(Relaxed) as f64 / frames.max(1) as f64,
        LATE[1].load(Relaxed),
    )
}

/// Os ossos que carregam as coisas, a partir do corpo de V, na última pose desenhada.
struct Body {
    at: Option<Instant>,
    bones: [Pose; BONES],
    /// Onde o primeiro osso foi dado como certo, no mundo.
    put: Option<Vec3>,
}

static BODY: Mutex<Body> = Mutex::new(Body {
    at: None,
    bones: [Pose::IDENTITY; BONES],
    put: None,
});

/// Uma pose mais velha que isto não vale: V está num veículo ou numa cena, ou saiu do mundo.
const OLD: Duration = Duration::from_millis(500);

impl Body {
    /// Onde os ossos estão agora que V está em `me`.
    fn step(&mut self, now: Instant, me: Pose) -> Option<[Pose; BONES]> {
        self.at.filter(|at| now - *at < OLD)?;
        let bones = self.bones.map(|b| me * b);
        self.put = Some(bones[0].position);
        Some(bones)
    }
}

/// A pose que vai ser desenhada: os ossos a partir do corpo, e onde os olhos veem o primeiro, no mundo. Da thread da animação: só uma
/// trava curta.
pub(crate) fn see(bones: [Pose; BONES], first: Vec3) {
    if SHOWN.load(Relaxed) == 0 {
        return;
    }
    let mut body = BODY.lock().unwrap_or_else(PoisonError::into_inner);
    (body.at, body.bones) = (Some(Instant::now()), bones);
    if let Some(put) = body.put.take() {
        let late = (put.distance(first) * 1000.0) as u64;
        LATE[0].fetch_add(late, Relaxed);
        LATE[1].fetch_max(late, Relaxed);
    }
}

/// Os números de tudo o que já esteve à vista, só nas compilações de teste: para conferir que saiu.
#[cfg(debug_assertions)]
static IDS: Mutex<Vec<u64>> = Mutex::new(Vec::new());

#[cfg(debug_assertions)]
pub fn ids() -> Vec<u64> {
    IDS.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

fn note_id(_id: u64) {
    #[cfg(debug_assertions)]
    {
        let mut ids = IDS.lock().unwrap_or_else(PoisonError::into_inner);
        if !ids.contains(&_id) {
            ids.push(_id);
        }
    }
}

/// Uma coisa que devia estar no corpo.
pub(crate) struct Want {
    pub place: Place,
    pub kind: Kind,
    /// Nunca 0. Muda quando a coisa muda.
    pub key: u64,
    pub from: From,
}

/// De onde sai o modelo. Tudo só para ler: nada muda no inventário.
pub(crate) enum From {
    /// Os dados de um item de V: o modelo sai com as peças dele.
    Data(Held),
    /// O número de uma peça, que não é um item de V.
    Part(Held),
}

impl From {
    fn data(self, inside: &Inside, owner: u64) -> Result<Held, String> {
        match self {
            Self::Data(data) => Ok(data),
            Self::Part(id) => {
                // Dados avulsos, que não entram em inventário nenhum.
                let makes = inside.system("gameInventoryManager")?;
                let ask = [Arg::Held(&id), Arg::Object(owner)];
                inside.call(makes, "CreateBasicItemData", &ask)?.value()
            }
        }
    }
}

struct Worn {
    hold: usize,
    key: u64,
    loose: Loose,
    /// O que o jogo já sabe: visível ou não.
    visible: bool,
}

#[derive(Default)]
pub(crate) struct Stowed {
    worn: Vec<Worn>,
    /// O que o jogo recusou: não insiste.
    refused: Vec<(usize, u64)>,
}

impl Stowed {
    /// Deixa no corpo o que está em `wants`, e só isso.
    pub fn dress(
        &mut self,
        _: Shows,
        inside: &Inside,
        player: u64,
        wants: Vec<Want>,
    ) -> Result<(), String> {
        let wants: Vec<_> = wants
            .into_iter()
            .filter_map(|w| Some((hold_of(w.place, w.kind)?, w)))
            .collect();
        let mut result = Ok(());
        let stays = |w: &Worn| {
            let same = |(h, want): &(usize, Want)| *h == w.hold && want.key == w.key;
            wants.iter().any(same)
        };
        let (keep, leave): (Vec<_>, Vec<_>) = self.worn.drain(..).partition(stays);
        self.worn = keep;
        for old in leave {
            result = result.and(old.loose.drop_it(inside));
        }
        for (hold, want) in wants {
            let had = self.worn.iter().any(|w| w.hold == hold);
            if had || self.refused.contains(&(hold, want.key)) {
                continue;
            }
            let new = want
                .from
                .data(inside, player)
                .and_then(|data| Loose::ask(inside, player, &data, Vec3::ZERO, Quat::IDENTITY));
            match new {
                Ok(loose) => self.worn.push(Worn {
                    hold,
                    key: want.key,
                    loose,
                    visible: true,
                }),
                Err(e) => {
                    self.refused.push((hold, want.key));
                    REFUSED.fetch_add(1, Relaxed);
                    result = Err(e);
                }
            }
        }
        SHOWN.store(self.worn.len() as u32, Relaxed);
        result
    }

    /// Some do corpo o que está numa das mãos, e volta quando sai dela.
    pub fn hide(&mut self, inside: &Inside, in_hands: [u64; 2]) -> Result<(), String> {
        for worn in &mut self.worn {
            let visible = !in_hands.contains(&worn.key);
            // O jogo cria o objeto alguns quadros depois.
            let Some(object) = worn.loose.object().filter(|_| visible != worn.visible) else {
                continue;
            };
            let event = inside.create("enteventsSetVisibility")?;
            let fields = event.object().ok_or("sem o aviso de esconder")?;
            inside.set(fields, "visible", &Arg::Bool(visible))?;
            inside.call(object, "QueueEvent", &[Arg::Held(&event)])?;
            worn.visible = visible;
        }
        Ok(())
    }

    /// Leva cada coisa ao osso dela. A cada quadro. Devolve onde a mão pega as que estão à vista, no espaço do headset.
    pub fn place(
        &mut self,
        inside: &Inside,
        player: u64,
        left_handed: bool,
    ) -> Result<Seen, String> {
        let mut seen = Seen::default();
        if self.worn.is_empty() {
            return Ok(seen);
        }
        let start = Instant::now();
        let feet = inside.call(player, "GetWorldPosition", &[])?.value()?;
        let [x, y, z, ..] = feet.floats()[..] else {
            return Err("V sem lugar no mundo".into());
        };
        let turn = inside.call(player, "GetWorldOrientation", &[])?.value()?;
        let [a, b, c, d] = turn.floats()[..] else {
            return Err("V sem direção no mundo".into());
        };
        let me = Pose::new(Vec3::new(x, y, z), Quat::new(a, b, c, d));
        let mut body = BODY.lock().unwrap_or_else(PoisonError::into_inner);
        let bones = body.step(start, me);
        drop(body);
        let Some(bones) = bones else {
            return Ok(seen);
        };
        let view = WORLD.read();
        for worn in &mut self.worn {
            let Some(id) = worn.loose.id() else { continue };
            note_id(id);
            let hold = &HOLDS[worn.hold];
            let (at, turn) = hold.local(left_handed);
            let to = bones[hold.bone as usize] * Pose::new(at, turn);
            worn.loose.move_to(inside, to.position, to.rotation)?;
            if let (true, Some(view), Some(i)) = (worn.visible, view, hold.place.index()) {
                seen[i] = Some(view.seen(to.transform_point(hold.grab()), &crate::axes()));
            }
        }
        PLACED[0].fetch_add(1, Relaxed);
        PLACED[1].fetch_add(start.elapsed().as_micros() as u64, Relaxed);
        Ok(seen)
    }

    /// Tira tudo.
    pub fn clear(&mut self, inside: &Inside) -> Result<(), String> {
        self.refused.clear();
        SHOWN.store(0, Relaxed);
        let gone: Vec<_> = (self.worn.drain(..))
            .map(|w| w.loose.drop_it(inside))
            .collect();
        BODY.lock().unwrap_or_else(PoisonError::into_inner).at = None;
        gone.into_iter().fold(Ok(()), Result::and)
    }

    /// Outra partida: o jogo já desfez o mundo de antes, e só resta soltar os pedidos.
    pub fn forget(&mut self) {
        self.refused.clear();
        SHOWN.store(0, Relaxed);
        for worn in self.worn.drain(..) {
            let _ = worn.loose.let_go();
        }
        BODY.lock().unwrap_or_else(PoisonError::into_inner).at = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_nothing_may_be_put_in_the_game() {
        assert!(shows().is_none(), "desligado até alguém pedir");
        set_on(true);
        assert!(shows().is_some());
        set_on(false);
        assert!(shows().is_none());
    }

    #[test]
    fn the_bones_go_with_the_body() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let chest = Pose::new(Vec3::new(0.0, 0.2, 1.3), Quat::IDENTITY);
        let mut body = Body {
            at: None,
            bones: [chest; BONES],
            put: None,
        };
        // V virada para a esquerda, a 10 m dali: a frente dela, em +Y, passa a ser -X.
        let turn = Quat::from_axis_angle(Vec3::new(0.0, 0.0, 1.0), std::f32::consts::FRAC_PI_2);
        let me = Pose::new(Vec3::new(10.0, 0.0, 5.0), turn);
        assert!(body.step(at(0), me).is_none(), "sem pose ainda");
        body.at = Some(at(0));
        let there = body.step(at(16), me).unwrap()[0].position;
        assert!(there.distance(Vec3::new(9.8, 0.0, 6.3)) < 1e-4, "{there:?}");
        assert!(body.step(at(2000), me).is_none(), "pose velha");
    }
}

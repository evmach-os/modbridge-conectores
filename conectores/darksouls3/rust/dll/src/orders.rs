//! O que os scripts pedem. Quase tudo é feito na hora; virar a câmera e trocar de arma levam um tempo, e a resposta só sai no fim; andar,
//! seguir e atacar são ordens que um personagem cumpre até acabar ou receber outra.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use mb_loader::memory::ProcessMemory;
use mb_shim::errand::{Blows, Errand, Goal};
use mb_shim::link::plain_result;
use mb_shim::reading;
use mb_shim::v1::{
    Command, CommandResult, EntityState, ResultCode, Vec3, command::Op, command_result::Payload,
    look_at_request, look_request, value::Kind,
};

use crate::camera::{self, Aim, End};
use crate::walk::{self, Course};
use crate::world::{self, Being, Write};
use crate::{objects, pad};

/// Entre dois toques para trocar de arma: o tempo de o personagem guardar uma e sacar a outra.
pub const SWAP: Duration = Duration::from_millis(480);
const SWAPS: usize = world::PER_HAND + 1;
/// Os textos dos personagens chegam a quem está perto.
const HEARD_M: f32 = 30.0;
/// Onde olhar numa pessoa, acima dos pés.
const CHEST_M: f32 = 1.2;

const ARRIVED_M: f32 = 1.0;
/// O primeiro golpe de quase todo personagem do jogo, e o tempo entre um e outro.
const STRIKE: i32 = 3000;
const BLOWS: Blows = Blows {
    reach_m: 2.2,
    every: Duration::from_millis(2600),
};

type Fault = (ResultCode, String);
type Answer = Result<Option<Payload>, Fault>;

/// Em quanto tempo o jogo devolve quem não podia estar ali.
const SETTLES: Duration = Duration::from_millis(200);
/// Quanto dura um olhar: quem acaba de acordar demora mais de um segundo para começar a virar.
const STARE: Duration = Duration::from_secs(3);
/// Parado numa pose do cenário (rezando, deitado) até a pessoa chegar perto.
const POSING: std::ops::Range<i32> = 700..1000;
/// O jogo decide o movimento a cada quadro, para quem está perto.
const NOTICE: Duration = Duration::from_millis(600);

/// Algo que ainda vai acabar.
enum Chore {
    /// Levado a um lugar: o jogo devolve quem cai dentro de uma parede.
    Arrive {
        who: u32,
        to: [f32; 3],
        since: Instant,
    },
    /// Esperando o jogo mover quem recebeu a ordem.
    Obey {
        who: u32,
        mover: u64,
        until: Instant,
    },
    /// Quem está na mira, se for alguém.
    Look(Option<u32>),
    Swap {
        hand: usize,
        slot: usize,
        next: Instant,
        left: usize,
    },
}

#[derive(Default)]
pub struct Orders {
    waiting: Vec<(u64, Chore, Instant)>,
    errands: HashMap<u32, Errand>,
}

/// Chegou e ficou? `None` = ainda não dá para dizer.
fn arrived(at: Option<[f32; 3]>, to: [f32; 3], after: Duration) -> Option<Answer> {
    if after < SETTLES {
        return None;
    }
    // Na altura não: quem chega no ar cai.
    let near = at.is_some_and(|at| (at[0] - to[0]).hypot(at[2] - to[2]) < 2.0);
    let why = "o jogo não deixou ficar ali: o lugar pode estar dentro de uma parede, ou o personagem, longe demais";
    Some(if near {
        Ok(None)
    } else {
        Err((ResultCode::Unavailable, why.to_string()))
    })
}

/// Quanto tempo temos, com folga para a resposta chegar.
fn patience(command: &Command) -> Duration {
    let given = Duration::from_millis(command.timeout_ms.max(0) as u64);
    let given = if given.is_zero() {
        Duration::from_secs(2)
    } else {
        given
    };
    given.saturating_sub(Duration::from_millis(150))
}

fn wrong(why: impl Into<String>) -> Fault {
    (ResultCode::InvalidArgument, why.into())
}

fn write(all: impl IntoIterator<Item = Write>) -> Answer {
    let done = all.into_iter().all(|(at, b)| ProcessMemory.write(at, &b));
    done.then_some(None).ok_or_else(|| {
        let why = "o jogo não aceitou a mudança".to_string();
        (ResultCode::Error, why)
    })
}

fn point(v: &Vec3) -> Result<[f32; 3], Fault> {
    let all = [v.x, v.y, v.z];
    all.iter()
        .all(|v| v.is_finite())
        .then(|| all.map(|v| v as f32))
        .ok_or_else(|| wrong("posição inválida"))
}

/// Sem partida aberta não há quem joga.
const NO_GAME: &str = "entre na sua partida primeiro: o jogo está no menu ou carregando";

fn person<'a>(all: &'a [Being], id: &str) -> Result<&'a Being, Fault> {
    let found = all.iter().find(|b| {
        if id.is_empty() {
            b.player
        } else {
            world::entity_id(b.handle) == id
        }
    });
    found.ok_or_else(|| match id {
        "" => (ResultCode::Unavailable, NO_GAME.into()),
        _ => (
            ResultCode::NotFound,
            "essa entidade não está por perto".into(),
        ),
    })
}

/// Um personagem do jogo, vivo, que não é a pessoa.
fn npc<'a>(all: &'a [Being], id: &str) -> Result<&'a Being, Fault> {
    let b = person(all, id)?;
    if id.is_empty() || b.player {
        return Err(wrong("falta dizer qual personagem"));
    }
    (b.health[0] > 0).then_some(b).ok_or_else(|| {
        let why = "esse personagem está morto";
        (ResultCode::Unavailable, why.into())
    })
}

fn chest(b: &Being) -> [f32; 3] {
    let [x, y, z] = b.position;
    [x, y + CHEST_M, z]
}

fn turn_to(b: &Being, to: [f32; 3], ahead: bool) -> Course {
    let [dx, dz] = [to[0] - b.position[0], to[2] - b.position[2]];
    let long = dx.hypot(dz).max(1e-3);
    let yaw = world::facing(b.position, to);
    Course {
        ahead: if ahead {
            [dx / long, dz / long]
        } else {
            [0.0; 2]
        },
        yaw,
        calm: true,
    }
}

impl Orders {
    /// Ninguém mais manda: o jogo volta a decidir tudo.
    pub fn drop_all(&mut self) {
        *self = Self::default();
        pad::release();
    }

    /// `None` = a resposta vem depois, por [`Orders::tick`].
    pub fn answer(
        &mut self,
        command: &Command,
        beings: &[Being],
        now: &[EntityState],
    ) -> Option<CommandResult> {
        let id = command.request_id;
        let done = match self.begin(command, beings) {
            Ok(None) => self.act(command, beings),
            Ok(Some(chore)) => {
                self.waiting
                    .push((id, chore, Instant::now() + patience(command)));
                return None;
            }
            Err(e) => Some(Err(e)),
        };
        Some(done.map_or_else(|| reading::answer(command, now), |a| result(id, a)))
    }

    /// O que leva tempo.
    fn begin(&mut self, command: &Command, all: &[Being]) -> Result<Option<Chore>, Fault> {
        Ok(Some(match command.op.as_ref() {
            Some(Op::Look(l)) => {
                person(all, "")?;
                let (angles, _) = camera::now()
                    .ok_or_else(|| (ResultCode::Unavailable, "não há câmera agora".to_string()))?;
                let mut whom = None;
                let aim = match &l.target {
                    None => return Err(wrong("falta dizer para onde olhar")),
                    Some(look_request::Target::Rotation(r)) => {
                        Aim::Angles(camera::turned([r.yaw, r.pitch]))
                    }
                    Some(look_request::Target::Delta(r)) => {
                        let [yaw, up] = camera::turned([r.yaw, r.pitch]);
                        Aim::Angles([angles[0] + yaw, angles[1] + up])
                    }
                    Some(look_request::Target::Position(p)) => Aim::Point(point(p)?),
                    Some(look_request::Target::EntityId(id)) => {
                        let b = person(all, id)?;
                        if b.player {
                            return Err(wrong("a câmera já acompanha quem joga"));
                        }
                        whom = Some(b.handle);
                        Aim::Point(chest(b))
                    }
                };
                if matches!(aim, Aim::Angles([yaw, up]) if !(yaw.is_finite() && up.is_finite())) {
                    return Err(wrong("ângulo inválido"));
                }
                // Um pedido novo toma o lugar do anterior.
                self.waiting
                    .retain(|(_, c, _)| !matches!(c, Chore::Look(_)));
                camera::turn(aim);
                Chore::Look(whom)
            }
            Some(Op::Teleport(t)) => {
                let b = person(all, &t.entity_id)?;
                let to = point(
                    t.position
                        .as_ref()
                        .ok_or_else(|| wrong("falta a posição"))?,
                )?;
                let yaw = t.rotation.as_ref().filter(|_| !t.keep_rotation);
                let place = world::place(b, to.map(f64::from), yaw.map(|r| r.yaw));
                write(place.map_err(wrong)?)?;
                Chore::Arrive {
                    who: b.handle,
                    to,
                    since: Instant::now(),
                }
            }
            Some(Op::SelectSlot(s)) => {
                person(all, "")?;
                let slot = usize::try_from(s.slot).ok();
                let slot = slot.filter(|s| *s < 2 * world::PER_HAND);
                let slot = slot.ok_or_else(|| wrong("a barra tem 6 lugares: de 0 a 5"))?;
                self.waiting
                    .retain(|(_, c, _)| !matches!(c, Chore::Swap { .. }));
                Chore::Swap {
                    hand: usize::from(slot < world::PER_HAND),
                    slot: slot % world::PER_HAND,
                    next: Instant::now(),
                    left: SWAPS,
                }
            }
            Some(Op::MoveTo(m)) => {
                let b = npc(all, &m.npc_id)?;
                let to = m
                    .position
                    .as_ref()
                    .ok_or_else(|| wrong("falta a posição"))?;
                let stop = (m.stop_distance_m as f32).max(ARRIVED_M);
                self.send(
                    b,
                    Goal::Point {
                        to: point(to)?,
                        stop,
                    },
                )?
            }
            Some(Op::Follow(f)) if !f.stop => {
                let b = npc(all, &f.npc_id)?;
                let whom = person(all, &f.target_id)?.handle;
                if whom == b.handle {
                    return Err(wrong("ninguém segue a si mesmo"));
                }
                let near = (f.min_distance_m as f32).max(2.0);
                let far = (f.max_distance_m as f32).max(near);
                self.send(b, Goal::Follow { whom, near, far })?
            }
            Some(Op::AttackTarget(a)) if !a.target_id.is_empty() => {
                let b = npc(all, &a.npc_id)?;
                let whom = person(all, &a.target_id)?.handle;
                if whom == b.handle {
                    return Err(wrong("ninguém ataca a si mesmo"));
                }
                self.send(b, Goal::Attack { whom })?
            }
            _ => return Ok(None),
        }))
    }

    /// Continua o que foi pedido. Devolve as respostas que ficaram prontas.
    pub fn tick(&mut self, all: &[Being]) -> Vec<CommandResult> {
        self.walk(all);
        let mut done = Vec::new();
        // Só quem pediu recebe: o console de teste tem as próprias ordens.
        let looking = self
            .waiting
            .iter()
            .any(|(_, c, _)| matches!(c, Chore::Look(_)));
        let ended = looking.then(camera::ended).flatten();
        let mut useless = Vec::new();
        self.waiting.retain_mut(|(id, chore, until)| {
            let end = match chore {
                _ if all.is_empty() => Some(Err((
                    ResultCode::Unavailable,
                    "a partida fechou no meio".to_string(),
                ))),
                Chore::Arrive { who, to, since } => {
                    let at = all.iter().find(|b| b.handle == *who).map(|b| b.position);
                    arrived(at, *to, since.elapsed())
                }
                Chore::Obey { mover, .. } if walk::obeyed(*mover) => Some(Ok(None)),
                Chore::Obey { who, until, .. } => (Instant::now() > *until).then(|| {
                    useless.push(*who);
                    let why = "o jogo só move os personagens por perto: chegue mais perto dele";
                    Err((ResultCode::Unavailable, why.to_string()))
                }),
                Chore::Look(whom) => {
                    let target = whom.and_then(|w| all.iter().find(|b| b.handle == w));
                    if let Some(b) = target {
                        camera::follow(chest(b));
                    }
                    match ended {
                        Some(End::There) => Some(Ok(None)),
                        Some(End::Short([yaw, up])) => Some(Err((
                            ResultCode::Error,
                            format!(
                                "a câmera do jogo parou antes: faltaram {:.0}° de giro e {:.0}° de inclinação",
                                yaw.to_degrees().abs(),
                                up.to_degrees().abs()
                            ),
                        ))),
                        None => None,
                    }
                }
                Chore::Swap {
                    hand,
                    slot,
                    next,
                    left,
                } => swap(all, *hand, *slot, next, left),
            };
            // Quem perguntou desiste logo: melhor dizer o que houve do que calar.
            let late = Instant::now() >= *until;
            let end = end.or_else(|| {
                late.then(|| {
                    if matches!(chore, Chore::Look(_)) {
                        camera::stop();
                    }
                    let why = "não terminou a tempo".to_string();
                    Err((ResultCode::Timeout, why))
                })
            });
            let waiting = end.is_none();
            done.extend(end.map(|e| result(*id, e)));
            waiting
        });
        for who in useless {
            self.errands.remove(&who);
        }
        done
    }

    fn walk(&mut self, all: &[Being]) {
        let now = Instant::now();
        let find = |h: u32| {
            let b = all.iter().find(|b| b.handle == h && b.health[0] > 0)?;
            Some(b.position)
        };
        self.errands.retain(|handle, errand| {
            let b = all.iter().find(|b| b.handle == *handle && b.health[0] > 0);
            let Some((b, mover)) = b.and_then(|b| Some((b, b.mover?))) else {
                return false;
            };
            let Some(step) = errand.step(b.position, find, BLOWS, now) else {
                return false;
            };
            let calm = !matches!(errand.goal(), Goal::Attack { .. });
            let course = Course {
                calm,
                ..turn_to(b, step.to, step.go)
            };
            walk::steer(mover, course);
            if step.strike {
                let _ = write(world::animate(b, STRIKE));
            }
            true
        });
    }

    /// Pede que o jogo o vire e o segure assim. Falso = ele não decide nada sozinho, basta virar o corpo.
    fn stare(&mut self, b: &Being, whom: Option<u32>, to: [f32; 3]) -> bool {
        let table = objects::mover().filter(|_| b.thinks);
        let turns = table.is_some_and(|t| walk::start(t).is_ok());
        if turns {
            let now = Instant::now();
            let until = now + STARE;
            let goal = Goal::Stare { whom, to, until };
            self.errands.insert(b.handle, Errand::new(goal, now));
        }
        turns
    }

    /// Manda, e espera o jogo mover: a resposta só sai depois.
    fn send(&mut self, b: &Being, goal: Goal) -> Result<Chore, Fault> {
        let no = |why: &str| (ResultCode::Unavailable, why.to_string());
        let table = objects::mover().zip(b.mover.filter(|_| b.thinks));
        let (table, mover) = table.ok_or_else(|| no("esse é um corpo do cenário, não anda"))?;
        if POSING.contains(&b.doing) {
            return Err(no(
                "esse personagem ainda está parado numa pose: chegue perto dele",
            ));
        }
        walk::start(table).map_err(|e| (ResultCode::Error, e))?;
        walk::expect(mover);
        self.errands
            .insert(b.handle, Errand::new(goal, Instant::now()));
        Ok(Chore::Obey {
            who: b.handle,
            mover,
            until: Instant::now() + NOTICE,
        })
    }

    /// `None` = é só uma pergunta sobre quem está no mundo.
    fn act(&mut self, command: &Command, all: &[Being]) -> Option<Answer> {
        let press = |buttons, sticks, time| {
            person(all, "")?;
            pad::press(buttons, sticks, time);
            Ok(None)
        };
        let millis = |ms: i64| Duration::from_millis(ms.max(0) as u64);
        Some(match command.op.as_ref()? {
            Op::SetMovement(m) => {
                let still = m.forward == 0.0 && m.strafe == 0.0;
                let run = if m.sprint && !still { pad::RUN } else { 0 };
                // Sem duração, anda até outra ordem (ou o teto do controle).
                let time = if still {
                    pad::TAP
                } else if m.duration_ms > 0 {
                    millis(m.duration_ms)
                } else {
                    Duration::MAX
                };
                press(run, Some([m.strafe, m.forward, 0.0, 0.0]), time)
            }
            Op::Jump(_) => press(pad::JUMP, None, pad::TAP),
            Op::Attack(_) => press(pad::ATTACK, None, pad::TAP),
            Op::UseItem(u) if u.hand == "off" => {
                press(pad::BLOCK, None, millis(u.hold_ms).max(pad::TAP))
            }
            Op::UseItem(u) => press(pad::USE, None, millis(u.hold_ms).max(pad::TAP)),
            Op::SetEntityParameters(s) => person(all, &s.entity_id).and_then(|b| {
                let all: Result<Vec<_>, _> = s
                    .parameters
                    .iter()
                    .map(|(name, v)| {
                        let v = match v.kind {
                            Some(Kind::IntValue(v)) => v as f64,
                            Some(Kind::DoubleValue(v)) => v,
                            _ => return Err(format!("{name}: precisa ser um número")),
                        };
                        world::set(b, name, v)
                    })
                    .collect();
                write(all.map_err(wrong)?)
            }),
            Op::GetWorld(_) => person(all, "").map(|b| {
                Some(Payload::World(world::about(
                    &ProcessMemory,
                    objects::get(objects::WORLD),
                    objects::get(objects::GAME_DATA),
                    objects::get(objects::TEXTS),
                    b,
                )))
            }),
            Op::GetInventory(_) => person(all, "").and_then(|b| {
                let bag = world::inventory(&ProcessMemory, objects::get(objects::TEXTS), b);
                let bag = bag.ok_or((ResultCode::Error, "não li o inventário".into()))?;
                Ok(Some(Payload::Inventory(bag)))
            }),
            Op::Chat(c) => person(all, "").and_then(|_| show(None, &c.message)),
            Op::Say(s) => person(all, "").and_then(|me| {
                let b = npc(all, &s.npc_id)?;
                let reach = if s.radius_m > 0.0 {
                    s.radius_m as f32
                } else {
                    HEARD_M
                };
                if world::distance(b.position, me.position) > reach {
                    return Err((
                        ResultCode::Unavailable,
                        "está longe demais para ouvir".into(),
                    ));
                }
                show(Some(&b.name), &s.text)
            }),
            Op::LookAt(l) => npc(all, &l.npc_id).and_then(|b| {
                let (whom, to) = match &l.target {
                    Some(look_at_request::Target::Position(p)) => (None, point(p)?),
                    Some(look_at_request::Target::EntityId(id)) => {
                        let who = person(all, id)?;
                        (Some(who.handle), who.position)
                    }
                    None => return Err(wrong("falta dizer para onde olhar")),
                };
                let busy = self.errands.get(&b.handle);
                if busy.is_some_and(|e| !matches!(e.goal(), Goal::Stare { .. })) {
                    let why = "ele está cumprindo outra ordem".to_string();
                    return Err((ResultCode::Unavailable, why));
                }
                if !self.stare(b, whom, to) {
                    write([world::face(b, world::facing(b.position, to))])?;
                }
                Ok(None)
            }),
            Op::PlayAnimation(p) => npc(all, &p.npc_id).and_then(|b| {
                let number = p.animation.trim().parse::<i32>().ok();
                let number = number
                    .filter(|n| (0..10_000_000).contains(n))
                    .ok_or_else(|| {
                        wrong("a animação é um número do jogo, como 3000 (o primeiro golpe)")
                    })?;
                if p.r#loop {
                    return Err(wrong("o jogo toca a animação uma vez só"));
                }
                write(world::animate(b, number))
            }),
            Op::Follow(f) if f.stop => npc(all, &f.npc_id).map(|b| {
                self.errands.remove(&b.handle);
                None
            }),
            Op::AttackTarget(a) if a.target_id.is_empty() => npc(all, &a.npc_id).map(|b| {
                self.errands.remove(&b.handle);
                None
            }),
            Op::SwapHands(_) => Err((
                ResultCode::Unsupported,
                "neste jogo as armas de uma mão não passam para a outra".into(),
            )),
            _ => return None,
        })
    }
}

fn result(id: u64, a: Answer) -> CommandResult {
    match a {
        Ok(payload) => CommandResult {
            payload,
            ..plain_result(id, ResultCode::Ok, "")
        },
        Err((code, why)) => plain_result(id, code, &why),
    }
}

/// Um aviso na tela.
fn show(who: Option<&str>, text: &str) -> Answer {
    let text = text.trim();
    if text.is_empty() {
        return Err(wrong("falta o texto"));
    }
    if text.starts_with('/') {
        let why = "este jogo não tem comandos de texto";
        return Err((ResultCode::Unsupported, why.into()));
    }
    match who.filter(|w| !w.is_empty()) {
        Some(who) => mb_d3d11::notice::say(&format!("{who}: {text}")),
        None => mb_d3d11::notice::say(text),
    }
    Ok(None)
}

fn swap(
    all: &[Being],
    hand: usize,
    slot: usize,
    next: &mut Instant,
    left: &mut usize,
) -> Option<Answer> {
    let hands = (all.first()).and_then(|me| world::hands(&ProcessMemory, me));
    let Some(hands) = hands else {
        return Some(Err((ResultCode::Error, "não li as armas".into())));
    };
    let now = Instant::now();
    if hands.holds(hand, slot) {
        return Some(Ok(None));
    }
    if now < *next {
        return None;
    }
    if *left == 0 {
        let why = "o personagem não trocou de arma agora (um menu aberto ou outra ação impede)";
        return Some(Err((ResultCode::Unavailable, why.into())));
    }
    *left -= 1;
    *next = now + SWAP;
    pad::press(pad::NEXT[hand], None, pad::TAP);
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::tests::someone_at;

    #[test]
    fn a_course_points_to_the_target() {
        let b = someone_at([1.0, 0.0, 1.0]);
        let c = turn_to(&b, [1.0, 5.0, 11.0], true);
        assert!(c.ahead[0].abs() < 1e-6 && (c.ahead[1] - 1.0).abs() < 1e-6);
        assert!((c.yaw.abs() - std::f32::consts::PI).abs() < 1e-5);
        assert_eq!(turn_to(&b, [1.0, 0.0, 9.0], false).ahead, [0.0; 2]);
    }

    #[test]
    fn a_teleport_only_counts_if_the_game_keeps_it() {
        let to = [5.0, 0.0, 5.0];
        assert!(arrived(Some(to), to, Duration::ZERO).is_none());
        assert!(
            arrived(Some([5.0, -9.0, 5.5]), to, SETTLES)
                .unwrap()
                .is_ok()
        );
        assert!(arrived(Some([0.0; 3]), to, SETTLES).unwrap().is_err());
        assert!(arrived(None, to, SETTLES).unwrap().is_err());
    }

    #[test]
    fn the_end_of_a_look_goes_to_who_asked() {
        camera::finish(End::There);
        let me = [someone_at([0.0; 3])];
        assert!(Orders::default().tick(&me).is_empty());
        let mut asked = Orders::default();
        let until = Instant::now() + Duration::from_secs(9);
        asked.waiting.push((7, Chore::Look(None), until));
        let said = asked.tick(&me);
        assert_eq!((said.len(), said[0].request_id), (1, 7));
    }

    #[test]
    fn without_a_game_nothing_is_done() {
        let mut orders = Orders::default();
        let ask = |op| Command {
            request_id: 3,
            op: Some(op),
            ..Command::default()
        };
        for op in [
            Op::Look(Default::default()),
            Op::SelectSlot(Default::default()),
            Op::Chat(Default::default()),
            Op::MoveTo(Default::default()),
            Op::Jump(Default::default()),
        ] {
            let said = orders.answer(&ask(op), &[], &[]).unwrap();
            assert_eq!((said.request_id, said.code()), (3, ResultCode::Unavailable));
        }
    }
}

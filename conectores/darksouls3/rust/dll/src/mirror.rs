//! Só para quem testa: o amigo da sala é a própria pessoa, um pouco ao lado. Tudo o que a sala mandaria a outro computador volta para este, com o
//! atraso de uma rede, e passa pelo mesmo caminho: o corpo dele nasce, renasce numa viagem, troca de arma e luta como numa partida.

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Mutex, PoisonError};

use mb_darksouls3_coop::{Coop, Out, Someone};
use mb_shim::v1::coop_request::Action;
use mb_shim::v1::value::Kind;
use mb_shim::v1::{
    Command, CoopPoseFrame, CoopPuppetAction, CoopPuppetEquip, CoopPuppetSpawn, CoopRequest,
    CoopShare, CoopStream, CoopTerms, Event, Vec3,
};

use crate::friends::Friends;
use crate::world::Being;

pub static ON: AtomicBool = AtomicBool::new(false);
static TOLD: Mutex<String> = Mutex::new(String::new());

const MINE: u32 = 1 << 24;
const HIS: u32 = 2 << 24;
const LATE_MS: i64 = 75;
/// Ao lado, para os dois corpos aparecerem.
const ASIDE: f32 = 1.5;

enum Post {
    Said(Box<Event>),
    Poses(CoopPoseFrame),
}

#[derive(Default)]
pub struct Mirror {
    open: bool,
    asked: bool,
    born: bool,
    hand: Option<String>,
    body: Option<String>,
    wire: VecDeque<(i64, Post)>,
    last: Option<(i32, Option<(u32, i32)>)>,
}

pub fn told() -> String {
    std::mem::take(&mut TOLD.lock().unwrap_or_else(PoisonError::into_inner))
}

fn tell(now: i64, what: &str) {
    let mut all = TOLD.lock().unwrap_or_else(PoisonError::into_inner);
    let _ = writeln!(all, "{now} {what}");
}

impl Mirror {
    /// Depois de cada passo da sala, com o que ela mandaria.
    pub fn step(
        &mut self,
        coop: &mut Coop,
        friends: &mut Friends,
        (beings, people): (&[Being], &[Someone]),
        out: &Out,
        now: i64,
    ) {
        if !ON.load(Acquire) {
            return;
        }
        if !std::mem::replace(&mut self.open, true) {
            let stream = CoopStream {
                enabled: true,
                ..CoopStream::default()
            };
            say(coop, friends, people, Action::Stream(stream), now);
            let share = CoopShare {
                key: MINE,
                every: 1,
                ..CoopShare::default()
            };
            say(coop, friends, people, Action::Share(share), now);
            return;
        }
        if self.asked && !self.born && !out.results.is_empty() {
            self.born = true;
            tell(now, "o corpo nasceu pela primeira vez");
            if let Some(hand) = self.hand.clone() {
                say(coop, friends, people, equip(hand, String::new()), now);
            }
        }
        for e in &out.events {
            self.wire
                .push_back((now + LATE_MS, Post::Said(Box::new(e.clone()))));
        }
        if let Some(poses) = &out.poses {
            self.wire
                .push_back((now + LATE_MS, Post::Poses(poses.clone())));
        }
        while self.wire.front().is_some_and(|(at, _)| *at <= now) {
            match self.wire.pop_front().map(|(_, post)| post) {
                Some(Post::Said(e)) => {
                    if let Some(action) = self.hears(*e, now) {
                        say(coop, friends, people, action, now);
                    }
                }
                Some(Post::Poses(mut frame)) => {
                    frame.peer = 2;
                    frame.poses.retain(|p| p.key == MINE);
                    for p in &mut frame.poses {
                        (p.key, p.x) = (HIS, p.x + ASIDE);
                    }
                    coop.incoming(&frame, now);
                }
                None => {}
            }
        }
        let Some(me) = beings.first().filter(|b| b.player) else {
            return;
        };
        if !self.asked && self.body.is_some() {
            self.asked = true;
            let [x, y, z] = me.position.map(f64::from);
            let spawn = CoopPuppetSpawn {
                key: HIS,
                name: "Espelho".into(),
                body: self.body.clone().unwrap_or_default(),
                position: Some(Vec3 {
                    x: x + f64::from(ASIDE),
                    y,
                    z,
                }),
                ..CoopPuppetSpawn::default()
            };
            say(coop, friends, people, Action::PuppetSpawn(spawn), now);
            let two = CoopTerms {
                players: 2,
                ..CoopTerms::default()
            };
            say(coop, friends, people, Action::Terms(two), now);
        }
        let his = beings.iter().find(|b| b.made).map(|b| (b.handle, b.doing));
        let doing = (me.doing, his);
        if self.last.replace(doing) != Some(doing) {
            tell(now, &format!("eu {} ele {his:?}", me.doing));
        }
    }

    fn hears(&mut self, e: Event, now: i64) -> Option<Action> {
        let text = |kind| match kind {
            Some(Kind::StringValue(text)) => text,
            _ => String::new(),
        };
        let data = e.data.into_iter().map(|(k, v)| (k, text(v.kind)));
        let mut data: HashMap<String, String> = data.collect();
        let mut take = |name: &str| data.remove(name).unwrap_or_default();
        match e.r#type.as_str() {
            "coop.equipment" => {
                let hand = take("main_hand");
                self.hand = Some(hand.clone());
                self.born.then(|| equip(hand, String::new()))
            }
            "coop.body" => {
                let body = take("body");
                self.body = Some(body.clone());
                tell(now, "corpo ou arma mudou");
                self.born.then(|| equip(String::new(), body))
            }
            "coop.action" if self.born => {
                let (action, hand) = (take("action"), take("hand"));
                tell(now, &format!("{action} [{hand}]"));
                Some(Action::PuppetAction(CoopPuppetAction {
                    key: HIS,
                    action,
                    hand,
                }))
            }
            _ => None,
        }
    }
}

fn equip(main_hand: String, body: String) -> Action {
    Action::PuppetEquip(CoopPuppetEquip {
        key: HIS,
        main_hand,
        body,
        ..CoopPuppetEquip::default()
    })
}

fn say(coop: &mut Coop, friends: &mut Friends, people: &[Someone], action: Action, now: i64) {
    let request = CoopRequest {
        action: Some(action),
        ..CoopRequest::default()
    };
    let done = coop.answer(friends, &Command::default(), &request, people, now);
    if let Some(why) = done.filter(|r| !r.message.is_empty()) {
        tell(now, &format!("recusado: {}", why.message));
    }
}

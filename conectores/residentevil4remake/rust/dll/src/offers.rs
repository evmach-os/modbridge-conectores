//! O que o jogo oferece agora, para os gestos de corpo inteiro: alguém cambaleando ao alcance de um golpe final, alguém agarrado à
//! pessoa, um golpe a caminho, quem a acompanha. Quem reconhece o gesto é o [`mb_vr_hands::signs`]; aqui ele vira o botão.

use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_vr_hands::pad::button;
use mb_vr_hands::signs::{Call, Seen};

use crate::blade::Knife;
use crate::pad;
use crate::player::Player;

type GetStatic = extern "system-unwind" fn(Object) -> Object;
type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Is = extern "system-unwind" fn(Object, Object) -> bool;

/// Os botões de cada ação, no esquema de fábrica do jogo, lidos dele com `share.hid.Command.isDown`.
const INTERACT: u16 = button::A;
const CROUCH: u16 = button::B;
pub const ESCAPE: u16 = button::A;
const ORDER: u16 = button::R3;
const FATAL: u16 = button::A;

pub struct Offers {
    head_updater: Get,
    selector: Get,
    /// Há alguém ao alcance do chute ou do golpe final?
    fatal: Is,
    grappled: Is,
    crouched: Is,
    characters: GetStatic,
    partner: Get,
    /// Quem acompanha está na formação de perto?
    near: Is,
    /// Aparar e cravar.
    pub knife: Knife,
    #[cfg(debug_assertions)]
    commands: commands::Commands,
}

/// O que vale agora.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Now {
    pub fatal: bool,
    pub grappled: bool,
    pub crouched: bool,
    /// `None` = ninguém acompanha a pessoa.
    pub near: Option<bool>,
}

/// O que se lembra de um quadro para o outro.
#[derive(Debug, Clone, Copy, Default)]
pub struct Before {
    ducked: bool,
    /// Foi o corpo da pessoa que abaixou o personagem: só assim ele se ergue com ela.
    ours: bool,
}

impl Before {
    /// O personagem está abaixado porque a pessoa se abaixou.
    pub fn lowered(&self) -> bool {
        self.ours
    }
}

/// O que apertar. `free` = que mãos podem pegar algo do mundo.
fn wanted(now: Now, seen: &Seen, free: [bool; 2], before: &mut Before) -> u16 {
    let mut buttons = 0;
    if now.grappled {
        // Agarrada, a pessoa só se solta.
        return if seen.shake { ESCAPE } else { 0 };
    }
    if seen.ducked != before.ducked {
        before.ducked = seen.ducked;
        // Com um golpe a caminho, o mesmo botão é o desvio.
        if seen.ducked && !now.crouched {
            buttons |= CROUCH;
            before.ours = true;
        } else if !seen.ducked && std::mem::take(&mut before.ours) && now.crouched {
            buttons |= CROUCH;
        }
    }
    if now.fatal && seen.push.contains(&true) {
        buttons |= FATAL;
    }
    let grasp = (seen.grasp.iter().zip(free)).any(|(closed, free)| *closed && free);
    if grasp {
        buttons |= INTERACT;
    }
    // O botão alterna entre perto e longe: só serve quando muda para o que se pediu.
    let order = match (seen.call, now.near) {
        (Some(Call::Away), Some(near)) => near,
        (Some(Call::Near), Some(near)) => !near,
        _ => false,
    };
    if order {
        buttons |= ORDER;
    }
    buttons
}

fn some(o: Object) -> Option<Object> {
    (!o.is_null()).then_some(o)
}

impl Offers {
    pub fn find(types: &Db) -> Result<Self, String> {
        const PLAYER: &str = "chainsaw.PlayerBaseContext";
        const CHARACTERS: &str = "chainsaw.CharacterManager";
        macro_rules! function {
            ($of:expr, $name:literal, $kind:ty) => {{
                let at = types.address($of, $name, &[])? as usize;
                // SAFETY: o banco diz que ali está esta função; a assinatura é a do motor para ela.
                unsafe { std::mem::transmute::<usize, $kind>(at) }
            }};
        }
        Ok(Self {
            head_updater: function!("chainsaw.CharacterContext", "get_HeadUpdater", Get),
            selector: function!(
                "chainsaw.PlayerHeadUpdater",
                "get_TargetSelectorDriver",
                Get
            ),
            fatal: function!("chainsaw.PlayerTargetSelector", "get_IsTargetFatal", Is),
            grappled: function!(PLAYER, "get_IsInGrappleDamage", Is),
            crouched: function!(PLAYER, "get_IsCrouch", Is),
            characters: function!(CHARACTERS, "get_Instance", GetStatic),
            partner: function!(CHARACTERS, "getPartnerContextRef", Get),
            near: function!("chainsaw.PartnerBaseContext", "get_IsClosedPosition", Is),
            knife: Knife::find(types),
            #[cfg(debug_assertions)]
            commands: commands::Commands::find(types)?,
        })
    }

    pub fn now(&self, player: &Player) -> Now {
        let context = player.context;
        let head = some((self.head_updater)(context, player.who));
        #[cfg(debug_assertions)]
        if let Some(head) = head {
            self.commands.note(context, head);
        }
        let selector = head.and_then(|h| some((self.selector)(context, h)));
        let characters = some((self.characters)(context));
        let partner = characters.and_then(|c| some((self.partner)(context, c)));
        let now = Now {
            fatal: selector.is_some_and(|s| (self.fatal)(context, s)),
            grappled: (self.grappled)(context, player.who),
            crouched: (self.crouched)(context, player.who),
            near: partner.map(|p| (self.near)(context, p)),
        };
        #[cfg(debug_assertions)]
        self.commands.changed(now);
        now
    }

    /// Aperta o que os gestos pedem.
    pub fn apply(&self, now: Now, seen: &Seen, free: [bool; 2], before: &mut Before) {
        let buttons = wanted(now, seen, free, before);
        // Sacudir pede muitos toques, e não um comprido.
        if buttons == ESCAPE && now.grappled {
            pad::mash();
        } else if buttons != 0 {
            pad::press(buttons);
        }
        #[cfg(debug_assertions)]
        if buttons != 0 {
            crate::carry::note(format!("sinal {seen:?} em {now:?}: {buttons:#x}"));
        }
    }
}

/// Só para os testes: que ação do jogo cada botão pede. Com um `comandos.txt` ao lado das perguntas, anota as que começam.
#[cfg(debug_assertions)]
mod commands {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

    type IsDown = extern "system-unwind" fn(Object, Object, u32) -> bool;

    /// `chainsaw.PlayerCommandType`.
    const ALL: [(&str, i32); 17] = [
        ("agachar", 1699390205),
        ("mirar", 1385585625),
        ("faca", -1255202134),
        ("atirar", 1785394695),
        ("recarregar", -1802375891),
        ("terreno", -426378870),
        ("caixa", -22490438),
        ("agir", -1531137977),
        ("ordem", -1407004488),
        ("interagir", 1890601913),
        ("golpe final", -792466244),
        ("soltar com faca", 942818309),
        ("soltar apertando", 248675766),
        ("desviar", 57363640),
        ("aparar", -421715419),
        ("correr", 847302998),
        ("combate", -1558461207),
    ];

    pub struct Commands {
        command: Get,
        down: IsDown,
        before: AtomicU32,
        offered: std::sync::Mutex<Now>,
    }

    impl Commands {
        pub fn find(types: &Db) -> Result<Self, String> {
            let get = types.address("chainsaw.CharacterHeadUpdater", "get_Command", &[])?;
            let down = types.address("share.hid.Command", "isDown", &["System.UInt32"])?;
            // SAFETY: o banco diz que ali estão estas funções; as assinaturas são as do motor para elas.
            unsafe {
                Ok(Self {
                    command: std::mem::transmute::<usize, Get>(get as usize),
                    down: std::mem::transmute::<usize, IsDown>(down as usize),
                    before: AtomicU32::new(0),
                    offered: std::sync::Mutex::default(),
                })
            }
        }

        pub fn changed(&self, now: Now) {
            let mut last = self.offered.lock().unwrap();
            if std::mem::replace(&mut *last, now) != now {
                crate::carry::note(format!("oferta: {now:?}"));
            }
        }

        pub fn note(&self, context: Object, head: Object) {
            if !crate::carry::asked("comandos.txt") {
                return;
            }
            let Some(command) = some((self.command)(context, head)) else {
                return;
            };
            let on = |(i, (_, id)): (usize, &(&str, i32))| {
                u32::from((self.down)(context, command, id.cast_unsigned())) << i
            };
            let now: u32 = ALL.iter().enumerate().map(on).sum();
            let new = now & !self.before.swap(now, Relaxed);
            if new != 0 {
                let names = ALL.iter().enumerate();
                let names: Vec<_> = names
                    .filter(|(i, _)| new & (1 << i) != 0)
                    .map(|(_, (name, _))| *name)
                    .collect();
                crate::carry::note(format!("comandos: {}", names.join(", ")));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOBODY: [bool; 2] = [false; 2];

    #[test]
    fn a_push_only_strikes_who_staggers() {
        let push = Seen {
            push: [true, false],
            ..Seen::default()
        };
        let mut before = Before::default();
        assert_eq!(wanted(Now::default(), &push, NOBODY, &mut before), 0);
        let now = Now {
            fatal: true,
            ..Now::default()
        };
        assert_eq!(wanted(now, &push, NOBODY, &mut before), FATAL);
    }

    #[test]
    fn he_only_rises_with_the_person_if_he_lowered_with_the_person() {
        let mut before = Before::default();
        let mut at = |ducked, crouched| {
            let seen = Seen {
                ducked,
                ..Seen::default()
            };
            let now = Now {
                crouched,
                ..Now::default()
            };
            wanted(now, &seen, NOBODY, &mut before)
        };
        assert_eq!([at(true, false), at(true, true)], [CROUCH, 0]);
        assert_eq!([at(false, true), at(false, false)], [CROUCH, 0]);
        // Abaixado pelo botão, com a pessoa em pé o tempo todo.
        assert_eq!([at(false, true), at(true, true), at(false, true)], [0; 3]);
    }

    #[test]
    fn the_order_only_changes_what_was_asked() {
        let ask = |call, near| {
            let seen = Seen {
                call: Some(call),
                ..Seen::default()
            };
            let now = Now {
                near,
                ..Now::default()
            };
            wanted(now, &seen, NOBODY, &mut Before::default())
        };
        assert_eq!(ask(Call::Away, Some(true)), ORDER);
        assert_eq!(ask(Call::Away, Some(false)), 0);
        assert_eq!(ask(Call::Near, Some(false)), ORDER);
        assert_eq!(ask(Call::Near, None), 0, "sozinha, não há a quem pedir");
    }

    #[test]
    fn a_shake_frees_and_nothing_else_counts() {
        let seen = Seen {
            shake: true,
            grasp: [true; 2],
            ..Seen::default()
        };
        let now = Now {
            grappled: true,
            ..Now::default()
        };
        let both = [true; 2];
        assert_eq!(wanted(now, &seen, both, &mut Before::default()), ESCAPE);
        let free = wanted(Now::default(), &seen, both, &mut Before::default());
        assert_eq!(free, INTERACT);
    }
}

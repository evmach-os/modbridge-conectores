//! Quem segura um amigo não empurra a pessoa daqui. O jogo faz o inimigo que agarra alguém afastar todos a uns 3,5 m, para ninguém entrar
//! no movimento dos dois: sozinho não faz falta, e no co-op é uma parede invisível entre a pessoa e o amigo que ela quer soltar (medido em
//! 02/01/2027). Solto o amigo, o inimigo volta a empurrar como antes.

use std::collections::HashSet;

use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{function, some};

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Is = extern "system-unwind" fn(Object, Object) -> bool;
type Set = extern "system-unwind" fn(Object, Object, bool);

pub struct Calls {
    body: Get,
    hits: Get,
    on: Is,
    set: Set,
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        const HITS: &str = "chainsaw.HitController";
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                body: function(types, "chainsaw.CharacterContext", "get_BodyUpdater", &[])?,
                hits: function(
                    types,
                    "chainsaw.CharacterBodyUpdater",
                    "get_HitController",
                    &[],
                )?,
                on: function(types, HITS, "get_PressEnable", &[])?,
                set: function(types, HITS, "set_PressEnable", &["System.Boolean"])?,
            })
        }
    }

    fn hits(&self, c: Object, who: Object) -> Option<Object> {
        some((self.hits)(c, some((self.body)(c, who))?))
    }
}

/// Os que deixaram de empurrar por nossa causa.
#[derive(Default)]
pub struct Eased(HashSet<u32>);

impl Eased {
    /// Uma vez por quadro. `holding`: os que seguram um amigo; `all`: todos os que existem aqui.
    pub fn step(
        &mut self,
        c: Object,
        calls: &Calls,
        holding: &HashSet<u32>,
        all: impl Iterator<Item = (u32, Object)>,
    ) {
        if holding.is_empty() && self.0.is_empty() {
            return;
        }
        let mut still = HashSet::new();
        for (code, who) in all {
            let (holds, eased) = (holding.contains(&code), self.0.contains(&code));
            if !holds && !eased {
                continue;
            }
            let Some(hits) = calls.hits(c, who) else {
                continue;
            };
            if !holds {
                (calls.set)(c, hits, true);
            } else if (calls.on)(c, hits) {
                // O jogo pode ligá-lo de novo no meio do golpe: por isso a cada quadro.
                (calls.set)(c, hits, false);
                still.insert(code);
            } else if eased {
                still.insert(code);
            }
        }
        self.0 = still;
    }
}

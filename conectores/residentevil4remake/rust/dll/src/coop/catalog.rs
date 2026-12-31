//! Só para as provas: todos os movimentos que um corpo tem, para comparar o do amigo com o de quem joga aqui. Com `movimentos.txt` ao lado do
//! arquivo de `MODBRIDGE_PERGUNTA`, as listas saem em `movimentos-meus.csv` e `movimentos-dele.csv`.

use std::sync::OnceLock;

use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{function, some, text};
use mb_re_types::words::Words;

const MOTION: &str = "via.motion.Motion";
const BANK: &str = "via.motion.MotionBank";
const INFO: &str = "via.motion.MotionInfo";
const WHOLE: &str = "System.UInt32";

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Count = extern "system-unwind" fn(Object, Object) -> u32;
type Float = extern "system-unwind" fn(Object, Object) -> f32;
type Nth = extern "system-unwind" fn(Object, Object, u32) -> Object;
type CountOf = extern "system-unwind" fn(Object, Object, u32) -> u32;
type Fill = extern "system-unwind" fn(Object, Object, u32, u32, Object) -> bool;
type Create = extern "system-unwind" fn(Object, Object) -> Object;

struct Catalog {
    banks: Count,
    bank: Nth,
    id: Count,
    kind: Count,
    called: Get,
    count: CountOf,
    fill: Fill,
    create: Create,
    motion: Count,
    name: Get,
    end: Float,
    words: Words,
}

static CATALOG: OnceLock<Catalog> = OnceLock::new();

pub fn find(types: &Db) {
    match Catalog::find(types) {
        Ok(all) => _ = CATALOG.set(all),
        Err(why) => super::tell(&format!("sem a lista dos movimentos: {why}")),
    }
}

/// `motions`: o meu e o dele.
pub fn step(c: Object, motions: [Option<Object>; 2]) {
    let Some(file) = std::env::var_os("MODBRIDGE_PERGUNTA") else {
        return;
    };
    let asked = std::path::Path::new(&file).with_file_name("movimentos.txt");
    if !asked.exists() {
        return;
    }
    _ = std::fs::remove_file(&asked);
    for (motion, name) in motions.into_iter().zip(["meus", "dele"]) {
        let list = (CATALOG.get().zip(motion)).and_then(|(all, m)| all.list(c, m));
        let to = asked.with_file_name(format!("movimentos-{name}.csv"));
        crate::carry::answer(to, list.unwrap_or_default());
    }
}

impl Catalog {
    fn find(types: &Db) -> Result<Self, String> {
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                banks: function(types, MOTION, "getActiveMotionBankCount", &[])?,
                bank: function(types, MOTION, "getActiveMotionBank", &[WHOLE])?,
                id: function(types, BANK, "get_BankID", &[])?,
                kind: function(types, BANK, "get_BankType", &[])?,
                called: function(types, BANK, "get_Name", &[])?,
                count: function(types, MOTION, "getMotionCount", &[WHOLE])?,
                fill: function(types, MOTION, "getMotionInfoByIndex", &[WHOLE, WHOLE, INFO])?,
                create: function(
                    types,
                    "System.Activator",
                    "CreateInstance",
                    &["System.Type"],
                )?,
                motion: function(types, INFO, "get_MotionID", &[])?,
                name: function(types, INFO, "get_MotionName", &[])?,
                end: function(types, INFO, "get_MotionEndFrame", &[])?,
                words: Words::find(types)?,
            })
        }
    }

    /// Uma linha por movimento: banco, número, quadros, nome. As do começo com `#` são os bancos.
    fn list(&self, c: Object, motion: Object) -> Option<String> {
        use std::fmt::Write;
        let info = some((self.create)(c, self.words.class(c, INFO)?))?;
        let mut all = String::new();
        let mut done = std::collections::BTreeSet::new();
        for i in 0..(self.banks)(c, motion).min(512) {
            let Some(bank) = some((self.bank)(c, motion, i)) else {
                continue;
            };
            let id = (self.id)(c, bank);
            let called = some((self.called)(c, bank)).and_then(text);
            let called = called.unwrap_or_default();
            _ = writeln!(all, "# {id} {} {called}", (self.kind)(c, bank));
            done.insert(id);
        }
        for id in done {
            for i in 0..(self.count)(c, motion, id).min(4096) {
                if (self.fill)(c, motion, id, i, info) {
                    let name = some((self.name)(c, info)).and_then(text);
                    let (id2, end) = ((self.motion)(c, info), (self.end)(c, info));
                    _ = writeln!(all, "{id};{id2};{end};{}", name.unwrap_or_default());
                }
            }
        }
        Some(all)
    }
}

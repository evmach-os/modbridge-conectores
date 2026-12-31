//! O que muda na partida: chefe derrotado, fogueira acesa, outro lugar. Descansar numa fogueira também é estar em outro lugar.

use std::collections::{BTreeMap, HashMap, HashSet};

use mb_loader::memory::Memory;
use mb_shim::link::string_value;
use mb_shim::v1::{EntityRef, Event, Value, value::Kind};

use crate::flags::{BOSSES, Flags};
use crate::params::{self, Bonfire};
use crate::texts;

/// De onde ler.
#[derive(Clone, Copy)]
pub struct Sources {
    pub flags: u64,
    pub field: u64,
    pub params: u64,
    pub texts: u64,
}

/// Onde a pessoa está, já com o nome.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Place {
    pub id: String,
    pub name: String,
}

#[derive(Default)]
pub struct Story {
    fires: Vec<Bonfire>,
    /// O que já estava feito na última leitura; `None` = a partida acabou de abrir.
    done: Option<HashSet<u32>>,
    place: Option<Place>,
    seen: HashSet<String>,
}

fn told(kind: &str, who: Option<&EntityRef>, data: Vec<(&str, Value)>) -> Event {
    Event {
        r#type: kind.into(),
        source: who.cloned(),
        data: (data.into_iter().map(|(k, v)| (k.to_string(), v))).collect::<HashMap<_, _>>(),
        ..Event::default()
    }
}

impl Story {
    /// Fora da partida. A próxima leitura é o ponto de partida, e não uma novidade.
    pub fn leave(&mut self) {
        self.done = None;
        self.place = None;
        self.seen.clear();
    }

    /// Chefes e fogueiras desde a última vez.
    pub fn deeds<M: Memory>(&mut self, m: &M, from: Sources) -> Vec<Event> {
        if self.fires.is_empty() {
            self.fires = params::bonfires(m, from.params).unwrap_or_default();
        }
        let Some(flags) = Flags::open(m, from.flags, from.field) else {
            return Vec::new();
        };
        let bosses = BOSSES.iter().map(|b| (b.0, ("boss", b.1, texts::PEOPLE)));
        let fires = (self.fires.iter()).map(|f| (f.flag, ("bonfire", f.name, texts::BONFIRES)));
        let all: BTreeMap<_, _> = bosses.chain(fires).collect();
        let done: HashSet<u32> = (all.keys().copied())
            .filter(|id| flags.get(*id) == Some(true))
            .collect();
        let Some(before) = self.done.replace(done.clone()) else {
            return Vec::new();
        };
        let new = all
            .iter()
            .filter(|(id, _)| done.contains(id) && !before.contains(id));
        new.map(|(id, (kind, name, tables))| {
            let name = texts::find(m, from.texts, *tables, *name).unwrap_or_default();
            told(
                "quest.updated",
                None,
                vec![
                    ("quest", string_value(&format!("{kind}:{id}"))),
                    ("name", string_value(name.trim())),
                    ("state", string_value("completed")),
                    ("kind", string_value(kind)),
                ],
            )
        })
        .collect()
    }

    /// Mudou de lugar.
    pub fn moved(&mut self, who: Option<&EntityRef>, now: Place) -> Option<Event> {
        if now.id.is_empty() || self.place.as_ref() == Some(&now) {
            return None;
        }
        let first = self.seen.insert(now.id.clone());
        let old = self.place.replace(now.clone())?;
        Some(told(
            "location.changed",
            who,
            vec![
                ("location", string_value(&now.id)),
                ("name", string_value(&now.name)),
                ("kind", string_value("other")),
                ("previous", string_value(&old.id)),
                ("discovered", flag(first)),
            ],
        ))
    }

    /// A fogueira onde a pessoa está sentada, como lugar.
    pub fn fire<M: Memory>(&self, m: &M, texts: u64, entity: u32) -> Option<Place> {
        let fire = self.fires.iter().find(|f| f.entity == entity)?;
        let name = texts::find(m, texts, texts::BONFIRES, fire.name);
        Some(Place {
            id: format!("bonfire:{}", fire.flag),
            name: name.unwrap_or_default().trim().into(),
        })
    }
}

fn flag(on: bool) -> Value {
    Value {
        kind: Some(Kind::BoolValue(on)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flags::tests::{FIELD, MAN, turn};
    use mb_loader::fake::{BASE, Fake};

    fn text(e: &Event, key: &str) -> String {
        match e.data.get(key).and_then(|v| v.kind.clone()) {
            Some(Kind::StringValue(s)) => s,
            other => panic!("{key}: {other:?}"),
        }
    }

    #[test]
    fn a_deed_is_told_once() {
        let m = Fake::new(0x2_0000);
        crate::flags::tests::world(&m);
        let params = BASE + 0x8000;
        crate::params::tests::world(&m, params);
        let from = Sources {
            flags: MAN,
            field: FIELD,
            params,
            texts: BASE + 0x1_F000,
        };
        let mut story = Story::default();
        // O que já estava feito ao abrir a partida não é novidade.
        turn(&m, 14_000_001, true);
        assert!(story.deeds(&m, from).is_empty());
        turn(&m, 14_000_800, true);
        let told = story.deeds(&m, from);
        let ids: Vec<_> = told.iter().map(|e| text(e, "quest")).collect();
        assert_eq!(ids, ["boss:14000800"]);
        assert!(story.deeds(&m, from).is_empty());
        assert_eq!(
            story.fire(&m, from.texts, 4_001_951).unwrap().id,
            "bonfire:14000001"
        );
        story.leave();
        assert!(story.deeds(&m, from).is_empty());
    }

    #[test]
    fn leaving_a_place_and_coming_back() {
        let place = |id: &str| Place {
            id: id.into(),
            name: id.to_uppercase(),
        };
        let mut story = Story::default();
        assert!(story.moved(None, place("m40_00")).is_none());
        assert!(story.moved(None, place("m40_00")).is_none());
        let event = story.moved(None, place("m30_00")).unwrap();
        assert_eq!(text(&event, "location"), "m30_00");
        assert_eq!(text(&event, "previous"), "m40_00");
        assert_eq!(event.data["discovered"], flag(true));
        let back = story.moved(None, place("m40_00")).unwrap();
        assert_eq!(back.data["discovered"], flag(false));
    }
}

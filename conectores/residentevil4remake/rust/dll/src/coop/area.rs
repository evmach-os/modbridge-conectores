//! A área em que cada um está. O jogo só carrega o lugar para onde leva alguém quando ouve qual é a área dele: cada jogo conta aos
//! outros onde a pessoa está, junto do que o corpo dela faz.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use mb_coop::Pieces;
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{Four, function, list, some};
use mb_re_types::words::Words;

const AREA: &str = "a:";
const NAME: &str = "chainsaw.StageIdentifier";
/// Além disto o lugar pedido não é o de um amigo.
const NEAR_M: f32 = 12.0;

type Create = extern "system-unwind" fn(Object, Object) -> Object;
type Fill = extern "system-unwind" fn(Object, Object, i32);
type GetStatic = extern "system-unwind" fn(Object) -> Object;
type Ask = extern "system-unwind" fn(Object, Object, i32, *const Wish, i32);
type FillAt = extern "system-unwind" fn(Object, Object, i32, *const Four);
type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Look = extern "system-unwind" fn(Object, Object, Object) -> Object;
type Number = extern "system-unwind" fn(Object, Object) -> i32;
type Yes = extern "system-unwind" fn(Object, Object) -> bool;
type Of = extern "system-unwind" fn(Object, Object, i32) -> i32;

/// O que se quer de uma área (`System.Nullable` de `EnvSceneStatus`), passado pelo endereço. Sem nada, o jogo volta a decidir.
#[repr(C)]
#[derive(Default)]
struct Wish {
    has: u8,
    status: i32,
}

/// `chainsaw.EnvSceneStatus.Run`: carregada e ligada.
const RUN: i32 = 3;
/// De quem é o pedido: o jogo segue o de número mais alto, e este não é o que ele usa enquanto se joga.
const OURS: i32 = 3;
/// Quem carrega cada tipo de pedaço do mapa: as áreas, o que várias delas dividem, e a região inteira.
const LOADERS: [&str; 3] = [
    "chainsaw.EnvSceneManager",
    "chainsaw.LocationSceneManager",
    "chainsaw.PrefectureSceneManager",
];
const MAP: &str = "chainsaw.EnvSceneStructureDB";
/// De quanto em quanto tempo se relê o que o jogo quer em volta de alguém: uma porta aberta ou a história mudam a lista.
const AGAIN: Duration = Duration::from_millis(250);

/// Um pedaço do mapa: o tipo dele, na ordem de [`LOADERS`], e o número.
type Piece = (usize, i32);

/// Alguém num lugar: a área e a posição.
pub type Stay = (i32, [f32; 3]);

#[derive(Default)]
struct Asked {
    pieces: Pieces<Piece>,
    exact: Vec<i32>,
    /// Quem se assiste, e a pessoa daqui: as áreas deles.
    around: Option<(i32, i32)>,
    at: Option<Instant>,
}

pub struct Calls {
    words: Words,
    create: Create,
    fill: Fill,
    loaders: [(GetStatic, Ask); 3],
    map: GetStatic,
    fill_at: FillAt,
    /// O que o jogo carrega para quem está num lugar: a lista, e de cada item dela a área, o quanto, e se vem com o que as áreas dividem.
    entry: Look,
    targets: Get,
    target: Number,
    ready: Number,
    shares: Yes,
    /// O que uma área divide com outras, e a região dela.
    above: [Of; 2],
    /// O que se pediu ao jogo, por causa de quem, e quando.
    asked: RefCell<Asked>,
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        let make = "CreateInstance";
        const ENTRY: &str = "chainsaw.EnvSceneLoadData.StageInfo";
        const TARGET: &str = "chainsaw.EnvSceneLoadData.Target";
        let place = ["chainsaw.StageID", "via.vec3"];
        let loader = |of: &str| {
            // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
            unsafe {
                Ok::<(GetStatic, Ask), String>((
                    function(types, of, "get_Instance", &[])?,
                    function(types, of, "requestToChangeStatus", &[])?,
                ))
            }
        };
        let loaders = [
            loader(LOADERS[0])?,
            loader(LOADERS[1])?,
            loader(LOADERS[2])?,
        ];
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                words: Words::find(types)?,
                create: function(types, "System.Activator", make, &["System.Type"])?,
                fill: function(types, NAME, ".ctor", &["chainsaw.StageID"])?,
                loaders,
                map: function(types, MAP, "get_Instance", &[])?,
                fill_at: function(types, NAME, ".ctor", &place)?,
                entry: function(types, MAP, "getSceneLoadData", &[])?,
                targets: function(types, ENTRY, "get_TargetList", &[])?,
                target: function(types, TARGET, "get_Stage", &[])?,
                ready: function(types, TARGET, "get_ActualStatus", &[])?,
                shares: function(types, TARGET, "get_LoadLocation", &[])?,
                above: [
                    function(types, MAP, "GetLocID", &[])?,
                    function(types, MAP, "getPrefectureID", &[])?,
                ],
                asked: RefCell::default(),
            })
        }
    }

    /// O jogo mantém carregadas as áreas `exact`, com a pessoa onde ela está, e tudo o que carregaria para quem está em `beside`, como se
    /// ela estivesse lá. `own`: onde ela está. O que sai da lista volta a ser escolha dele.
    pub fn load(&self, c: Object, exact: &[i32], beside: Option<Stay>, own: Option<Stay>) {
        let mut asked = self.asked.borrow_mut();
        let around = beside.map(|b| (b.0, own.map_or(0, |o| o.0)));
        let fresh = around.is_none() || asked.at.is_some_and(|at| at.elapsed() < AGAIN);
        if fresh && asked.exact == exact && asked.around == around {
            return;
        }
        let mut theirs: Vec<_> = exact.iter().map(|area| ((0, *area), RUN)).collect();
        theirs.extend(beside.iter().flat_map(|b| self.around(c, *b)));
        let own = own.filter(|_| beside.is_some());
        let own = own.map(|o| mb_coop::around(&Pieces::new(), self.around(c, o)));
        let pieces = mb_coop::around(&own.unwrap_or_default(), theirs);
        let changes = mb_coop::around_changes(&asked.pieces, &pieces);
        for ((kind, number), ready) in &changes {
            let (get, ask) = self.loaders[*kind];
            let Some(loader) = some(get(c)) else { return };
            let wish = ready.map_or_else(Wish::default, |status| Wish { has: 1, status });
            ask(c, loader, *number, &wish, OURS);
        }
        if !changes.is_empty() {
            let all = pieces.iter().filter(|((kind, _), _)| *kind == 0);
            let all: Vec<_> = all.map(|((_, area), ready)| (*area, *ready)).collect();
            super::tell(&format!(
                "áreas mantidas para os amigos: {exact:?}; quem se assiste: {:?}; ao todo {all:?}",
                beside.map(|b| b.0)
            ));
        }
        *asked = Asked {
            pieces,
            exact: exact.to_vec(),
            around,
            at: Some(Instant::now()),
        };
    }

    /// O que o jogo carrega para quem está neste lugar, pela lista dele mesmo (`EnvSceneRequesterByLoadInfo.request`).
    fn around(&self, c: Object, (area, at): Stay) -> Vec<(Piece, i32)> {
        let mut all = Vec::new();
        let Some(map) = some((self.map)(c)) else {
            return all;
        };
        let mut add = |area: i32, ready: i32, shares: bool| {
            all.push(((0, area), ready));
            for (n, above) in self.above.iter().enumerate().filter(|_| shares) {
                let number = above(c, map, area);
                if number > 0 {
                    all.push(((n + 1, number), ready));
                }
            }
        };
        add(area, RUN, true);
        let name = self
            .words
            .class(c, NAME)
            .and_then(|n| some((self.create)(c, n)));
        let entry = name.and_then(|name| {
            (self.fill_at)(c, name, area, &Four([at[0], at[1], at[2], 0.0]));
            some((self.entry)(c, map, name))
        });
        let targets = entry.and_then(|e| some((self.targets)(c, e)));
        for target in targets.map(list).unwrap_or_default() {
            let of = (self.target)(c, target);
            if of <= 0 {
                continue;
            }
            add(of, (self.ready)(c, target), (self.shares)(c, target));
        }
        all
    }

    /// A área, como o jogo a recebe. Só vale até o fim da etapa.
    pub fn name(&self, c: Object, area: i32) -> Option<Object> {
        let made = some((self.create)(c, self.words.class(c, NAME)?))?;
        (self.fill)(c, made, area);
        Some(made)
    }
}

pub fn write(area: i32) -> String {
    format!("{AREA}{area}")
}

/// O texto vem de outro computador: só um número com cara de área passa.
pub fn read(text: &str) -> Option<i32> {
    let said = text.split(' ').find_map(|p| p.strip_prefix(AREA))?;
    (said.parse().ok()).filter(|area| (10_000..1_000_000).contains(area))
}

/// Onde está cada amigo, e a área, de quem já a disse.
pub type Friends = [([f32; 3], Option<i32>)];

/// Há um amigo neste lugar?
pub fn is_theirs(place: [f32; 3], friends: &Friends) -> bool {
    friends.iter().any(|(at, _)| far(*at, place) <= NEAR_M)
}

fn far(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

/// As áreas que quem hospeda mantém carregadas: as dos amigos, para os inimigos de lá existirem no jogo que os move. Sem repetir, em ordem.
pub fn theirs(friends: &Friends, own: Option<i32>) -> Vec<i32> {
    let mut all: Vec<_> = friends.iter().filter_map(|(_, area)| *area).collect();
    all.retain(|a| Some(*a) != own);
    all.sort_unstable();
    all.dedup();
    all
}

/// A área do amigo que quem caiu assiste, com o lugar dele.
pub fn beside(place: Option<[f32; 3]>, friends: &Friends) -> Option<Stay> {
    place.and_then(|at| Some((of(at, friends)?, at)))
}

/// A mesma área para quem joga: a casa 40201 fica dentro da 40200.
pub fn same(a: i32, b: i32) -> bool {
    a / 100 == b / 100
}

/// A área do amigo que está mais perto deste lugar.
pub fn of(place: [f32; 3], friends: &Friends) -> Option<i32> {
    let near = (friends.iter()).filter_map(|(at, area)| Some((far(*at, place), (*area)?)));
    let near = near.filter(|(far, _)| *far <= NEAR_M);
    near.min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, area)| area)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_keeps_the_friends_areas_and_not_its_own() {
        let at = |area| ([0.0; 3], area);
        let friends = [
            at(Some(40_510)),
            at(None),
            at(Some(40_505)),
            at(Some(40_510)),
        ];
        assert_eq!(theirs(&friends, Some(40_505)), [40_510]);
        assert_eq!(theirs(&friends, None), [40_505, 40_510]);
        assert!(theirs(&[], None).is_empty());
    }

    #[test]
    fn the_area_goes_with_what_the_body_does() {
        let said = format!("0:1000.160.0.0.0 d:7 {}", write(45_984));
        assert_eq!(read(&said), Some(45_984));
        assert!(
            !super::super::moves::read(&said).is_empty(),
            "os movimentos continuam lá"
        );
        for bad in ["", "a:", "a:x", "a:-1", "a:7", "a:99999999999"] {
            assert_eq!(read(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_place_has_the_area_of_the_friend_beside_it() {
        let friends = [
            ([0.0; 3], Some(40_100)),
            ([8.0, 0.0, 0.0], Some(40_200)),
            ([90.0, 0.0, 0.0], None),
        ];
        assert_eq!(of([6.0, 3.0, 0.0], &friends), Some(40_200));
        assert_eq!(of([50.0, 0.0, 0.0], &friends), None);
        // Sem a área ainda, é o lugar de um amigo do mesmo jeito: ninguém vai antes de haver chão.
        assert!(of([90.0; 3], &friends).is_none());
        assert!(is_theirs([90.0, 0.0, 1.0], &friends));
        assert_eq!(
            beside(Some([1.0, 0.0, 0.0]), &friends),
            Some((40_100, [1.0, 0.0, 0.0]))
        );
        assert_eq!(beside(None, &friends), None);
        assert!(!is_theirs([50.0, 0.0, 0.0], &friends));
    }
}

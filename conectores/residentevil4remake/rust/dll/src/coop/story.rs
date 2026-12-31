//! A história: o jogo a guarda em marcas, por grupos (um para cada lugar, capítulo, objetivo e cena), e tudo o que acontece liga e olha essas
//! marcas. Cada uma tem na sala um número, igual em qualquer computador. O capítulo também é uma marca: quem entra vai para o de quem
//! hospeda, e quando um avança os outros vão junto, pela troca de capítulo do próprio jogo.

use std::cell::RefCell;
use std::ops::Range;
use std::sync::OnceLock;
use std::time::Instant;

use mb_coop::turns::Slices;
use mb_coop::{Act, Chapter, Go, Mark, Told, chapter_at, chapter_split};
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::list::{array, objects};
use mb_re_types::object::{Slot, function, some, text};
use mb_re_types::words::Words;

use super::tell;

type GetStatic = extern "system-unwind" fn(Object) -> Object;
type Get = extern "system-unwind" fn(Object, Object) -> Object;
type FadeIn = extern "system-unwind" fn(Object, Object, i32, f32, Object, Object);
type IsFaded = extern "system-unwind" fn(Object, Object, i32) -> bool;
type Done = extern "system-unwind" fn(Object, Object) -> bool;
type Number = extern "system-unwind" fn(Object, Object) -> i32;
type Count = extern "system-unwind" fn(Object, Object) -> u32;
type Is = extern "system-unwind" fn(Object, Object, i32) -> bool;
type Do = extern "system-unwind" fn(Object, Object);
type Raise = extern "system-unwind" fn(Object, Object, Object, i32, i32);
type Create = extern "system-unwind" fn(Object, Object) -> Object;
type Fill = extern "system-unwind" fn(Object, Object, i32, Object);
/// A ficha de onde um capítulo começa, pela chave.
type Begin = extern "system-unwind" fn(Object, Object, i32) -> Object;
type Clock = extern "system-unwind" fn(Object, Object) -> u64;
type Ask = extern "system-unwind" fn(Object, Object, Object, Object);

/// Os três bits de cima que nenhum número do jogo usa.
const STORY: u32 = 7 << 29;
/// O primeiro grupo é o dos capítulos: vem antes de tudo o que é da história.
const CHAPTERS: u32 = 0;
const GROUPS: u32 = 0x1FFF;
/// O último é o dos chefes, um lugar para cada tipo de inimigo: `chainsaw.CharacterKindID` a partir daqui.
const BOSSES: u32 = GROUPS - 1;
/// O dos pedidos do mercador, um lugar para cada um ([`super::quests`]).
const REQUESTS: u32 = BOSSES - 1;
/// Quando a sala volta a um capítulo, a história recomeça dali: as marcas passam a levar a vez, nos três bits de cima do grupo. Um
/// conector que não a conhece recusa essas marcas, e nada se mistura.
const TIME: u32 = 26;
const EACH_TIME: u32 = 0x3FF;
const LAST_TIME: u32 = 6;
/// Quanto se espera para dizer que a pessoa ficou de fora: as marcas de quem hospeda chegam em partes.
const SURE_MS: i64 = 6_000;
/// A vez que não existe: aqui ficam os capítulos a que se pode voltar.
const BACK: u32 = 7 << 10;
const FIRST_KIND: i32 = 200_000;

/// Os grupos que valem em qualquer vez: o chefe vencido e o pedido cumprido não se desfazem numa volta.
fn is_alone(group: u32) -> bool {
    matches!(group, BOSSES | REQUESTS | BACK)
}

pub fn is_story(id: u32) -> bool {
    id & STORY == STORY
}

fn number(group: u32, place: u32) -> Option<u32> {
    let fits = group < EACH_TIME - 1 || is_alone(group);
    (fits && place <= 0xFFFF).then_some(STORY | group << 16 | place)
}

/// A mesma marca, na vez `time`. Um chefe vencido e uma volta não têm vez.
fn in_time(id: u32, time: u32) -> u32 {
    match place(id).0 {
        group if is_alone(group) => id,
        _ => id & !(7 << TIME) | time << TIME,
    }
}

/// De que vez é.
fn time(id: u32) -> u32 {
    match place(id).0 {
        group if is_alone(group) => 0,
        _ => id >> TIME & 7,
    }
}

/// O que se diz de cada capítulo, em ordem.
static CHAPTER_NAMES: OnceLock<Vec<String>> = OnceLock::new();

const A_BOSS: &str = "um chefe";

/// O chefe que uma marca conta. O jogo não guarda os nomes num lugar que se leia: aqui só os reconhecidos sem dúvida. O registro diz o
/// número dos outros.
fn boss(place: u32) -> &'static str {
    match place {
        6 => "El Gigante",
        7 => "Del Lago",
        11 => "Krauser",
        _ => A_BOSS,
    }
}

/// O que se fez numa marca da história, para o aviso. As outras não têm palavras: quem fala é o próprio jogo.
pub fn act(id: u32) -> Option<(Act, String)> {
    let (group, n) = place(id);
    match group {
        BOSSES => Some((Act::Boss, boss(n).to_string())),
        BACK => {
            let name = CHAPTER_NAMES.get()?.get(n as usize)?;
            Some((Act::Back, name.clone()))
        }
        _ => None,
    }
}

/// O grupo, sem a vez, e o lugar nele.
fn place(id: u32) -> (u32, u32) {
    let group = id >> 16 & GROUPS;
    let group = match group {
        group if is_alone(group) => group,
        _ => group & EACH_TIME,
    };
    (group, id & 0xFFFF)
}

/// As lições, os documentos lidos e o que é de teste são de cada um.
fn is_shared(group: &str) -> bool {
    const ALL: &[&str] = &[
        "Location",
        "Chapter",
        "PurposeStart",
        "EventTimelineStart",
        "EventTimelineEnd",
        "ShopItemUnlock",
        "RadioStart",
        "RadioInitialVoiceStart",
        "RadioEnd",
    ];
    ALL.contains(&group)
}

/// Um capítulo: o número no jogo, a chave de onde ele começa, e o que se diz à pessoa.
#[derive(Debug, PartialEq, Eq)]
struct Part {
    /// `cp10_chp1_2`: a campanha e o capítulo. Em ordem, é a ordem da história.
    name: String,
    id: i32,
    head: i32,
}

impl Part {
    fn campaign(&self) -> &str {
        self.name.split('_').next().unwrap_or_default()
    }
}

/// Quem volta a um capítulo não leva o que já fez nos seguintes; `again`: nem nele, porque a sala o joga de novo. Um grupo diz de qual é
/// pelo número: 201 é o `cp10_chp2_1`.
fn is_later(group: &str, number: i32, chapter: &str, again: bool) -> bool {
    let place = chapter.split_once("_chp").and_then(|(_, c)| {
        let (part, of) = c.split_once('_')?;
        Some(part.parse::<i32>().ok()? * 100 + of.parse::<i32>().ok()?)
    });
    matches!(group, "Chapter" | "PurposeStart")
        && place.is_some_and(|p| number > p || again && number == p)
}

/// `cp10_chp1_2` começa em `Campaign1001_Chp1_2_Head`.
fn parts(chapters: &[(String, i64)], heads: &[(String, i64)]) -> Vec<Part> {
    let one = |(name, id): &(String, i64)| {
        let (campaign, chapter) = name.split_once("_chp")?;
        let head = match campaign {
            "cp10" => format!("Campaign1001_Chp{chapter}_Head"),
            "cp11" => format!("Campaign1011_Chp{chapter}_Head"),
            _ => return None,
        };
        let (_, head) = heads.iter().find(|(n, _)| *n == head)?;
        Some(Part {
            name: name.clone(),
            id: *id as i32,
            head: *head as i32,
        })
    };
    let mut all: Vec<_> = chapters.iter().filter_map(one).collect();
    all.sort_by(|a, b| a.name.cmp(&b.name));
    all
}

pub struct Calls {
    all: GetStatic,
    groups: Slot,
    variables: Get,
    count: Count,
    group_name: Get,
    data: Get,
    group_number: Number,
    is_on: Is,
    raise: Raise,
    clear: Do,
    campaign: GetStatic,
    chapter: Number,
    places: GetStatic,
    begin: Begin,
    parts: Vec<Part>,
    words: Words,
    create: Create,
    fill: Fill,
    scene: Slot,
    flow: GetStatic,
    ask: Ask,
    stats: GetStatic,
    ongoing: Get,
    bosses: Get,
    boss_kind: Number,
    boss_end: Clock,
    saves: GetStatic,
    save_waits: Done,
    fades: GetStatic,
    is_dark: IsFaded,
    fade_in: FadeIn,
    /// O escurecimento entre uma parte do jogo e outra.
    between: i32,
    pub quests: Result<super::quests::Calls, String>,
    /// Os grupos da última leitura, com os objetos do jogo de que saíram.
    seen: RefCell<(Vec<usize>, Vec<Group>)>,
}

const CHANGE: &str = "chainsaw.GameStateInGameChapterChange";

/// Um grupo de marcas do jogo. `at` e `data` são os endereços dos objetos: só valem com o grupo ainda na lista do jogo.
#[derive(Clone)]
struct Group {
    at: usize,
    data: usize,
    name: String,
    /// Quantas marcas ele tem.
    count: u32,
}

impl Group {
    fn at(&self) -> Object {
        std::ptr::with_exposed_provenance_mut(self.at)
    }

    fn data(&self) -> Object {
        std::ptr::with_exposed_provenance_mut(self.data)
    }
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        const ALL: &str = "chainsaw.ScenarioFlagManager";
        const GROUP: &str = "chainsaw.ScenarioFlagManager.Group";
        const VARIABLES: &str = "via.userdata.UserVariables";
        const WHOLE: &str = "System.Int32";
        const CAMPAIGN: &str = "chainsaw.CampaignManager";
        const KEY: &str = "chainsaw.CampaignInitialSettingKey";
        const PLACES: &str = "chainsaw.EnvSceneStructureDB";
        const FLOW: &str = "share.MainModeManager";
        const STATS: &str = "chainsaw.GameStatsManager";
        const BOSS: &str = "chainsaw.BossLapTime";
        const SAVES: &str = "share.SaveDataManager";
        const FADES: &str = "share.FadeManager";
        const FADE: &str = "share.FadeManager.FadeType";
        let argument = format!("{CHANGE}.Argument");
        let scene = format!("{argument}.CSSetting");
        let parts = parts(
            &types.constants("chainsaw.ChapterID"),
            &types.constants(KEY),
        );
        if parts.is_empty() {
            return Err("não achei os capítulos".into());
        }
        CHAPTER_NAMES.get_or_init(|| parts.iter().map(|p| shown(&p.name)).collect());
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                all: function(types, ALL, "get_Instance", &[])?,
                groups: Slot::of(types, ALL, "_Group")?,
                variables: function(types, GROUP, "get_Variables", &[])?,
                count: function(types, VARIABLES, "getVariableCount", &[])?,
                group_name: function(types, GROUP, "get_Name", &[])?,
                data: function(types, GROUP, "get_DataName", &[])?,
                group_number: function(types, GROUP, "get_GroupNo", &[])?,
                is_on: function(types, GROUP, "isOn", &[WHOLE])?,
                raise: function(
                    types,
                    ALL,
                    "requestSetFlag",
                    &["System.String", WHOLE, WHOLE],
                )?,
                clear: function(types, GROUP, "clear", &[])?,
                campaign: function(types, CAMPAIGN, "get_Instance", &[])?,
                chapter: function(types, CAMPAIGN, "get_CurrentChapter", &[])?,
                places: function(types, PLACES, "get_Instance", &[])?,
                begin: function(types, PLACES, "getCampaignInitialSetting", &[KEY])?,
                parts,
                words: Words::find(types)?,
                create: function(
                    types,
                    "System.Activator",
                    "CreateInstance",
                    &["System.Type"],
                )?,
                fill: function(types, &argument, ".ctor", &[KEY, &scene])?,
                scene: Slot::of(types, &argument, "NextEventSetting")?,
                flow: function(types, FLOW, "get_Instance", &[])?,
                ask: function(
                    types,
                    FLOW,
                    "requestToChangeGameState",
                    &["System.Type", "share.GameStateArgument"],
                )?,
                stats: function(types, STATS, "get_Instance", &[])?,
                ongoing: function(types, STATS, "get_OngoingStats", &[])?,
                bosses: function(types, "chainsaw.OngoingStats", "get_BossLaps", &[])?,
                boss_kind: function(types, BOSS, "get_ID", &[])?,
                boss_end: function(types, BOSS, "get_EndTime", &[])?,
                saves: function(types, SAVES, "get_Instance", &[])?,
                save_waits: function(types, SAVES, "isSuspendGameSave", &[])?,
                fades: function(types, FADES, "get_Instance", &[])?,
                is_dark: function(types, FADES, "isCompletedFadeOut", &[FADE])?,
                fade_in: function(
                    types,
                    FADES,
                    "requestFadeIn",
                    &[FADE, "System.Single", "System.String", "System.Action"],
                )?,
                between: types
                    .constants(FADE)
                    .into_iter()
                    .find(|(name, _)| name == "INTER_GAMESTATE")
                    .and_then(|(_, n)| i32::try_from(n).ok())
                    .ok_or("não achei o escurecimento entre as partes")?,
                quests: super::quests::Calls::find(types),
                seen: RefCell::default(),
            })
        }
    }

    /// Os grupos que se dividem, em ordem de nome: a ordem do jogo não é promessa.
    ///
    /// Os nomes e a ordem só são lidos de novo quando a lista do jogo muda: são dezenas de textos.
    fn with_groups<T>(&self, c: Object, read: impl FnOnce(&[Group]) -> T) -> T {
        let all = some((self.all)(c)).and_then(|a| self.groups.get(a));
        let all = all.map(array).unwrap_or_default();
        let here: Vec<usize> = all.iter().map(|at| at.expose_provenance()).collect();
        let mut seen = self.seen.borrow_mut();
        if seen.0 != here {
            let one = |at: Object| {
                let at = some(at)?;
                let data = some((self.data)(c, at))?;
                let name = is_shared(&text(data)?).then(|| text((self.group_name)(c, at)))??;
                Some(Group {
                    at: at.expose_provenance(),
                    data: data.expose_provenance(),
                    name,
                    count: 0,
                })
            };
            let mut all: Vec<_> = all.into_iter().filter_map(one).collect();
            all.sort_by(|a, b| a.name.cmp(&b.name));
            *seen = (here, all);
        }
        for group in &mut seen.1 {
            let marks = some((self.variables)(c, group.at()));
            group.count = marks.map_or(0, |v| (self.count)(c, v));
        }
        read(&seen.1)
    }

    /// Quantas marcas há, contando todos os grupos.
    fn many(&self, c: Object) -> usize {
        self.with_groups(c, |all| all.iter().map(|g| g.count as usize).sum())
    }

    /// Das marcas dos grupos, em ordem, as ligadas neste trecho.
    fn between(&self, c: Object, part: Range<usize>) -> Vec<u32> {
        self.with_groups(c, |all| {
            let counts = all.iter().map(|g| g.count);
            let on = |(i, n): &(usize, u32)| (self.is_on)(c, all[*i].at(), *n as i32);
            let found = within(counts, part).filter(on);
            found.filter_map(|(i, n)| number(i as u32 + 1, n)).collect()
        })
    }

    /// Os chefes que a pessoa já venceu, pelo tempo que o próprio jogo anota de cada um.
    fn beaten(&self, c: Object) -> Vec<u32> {
        let now = some((self.stats)(c)).and_then(|s| some((self.ongoing)(c, s)));
        let all = now.and_then(|n| some((self.bosses)(c, n)));
        let one = |lap: Object| {
            let lap = some(lap).filter(|l| (self.boss_end)(c, *l) > 0)?;
            let kind = (self.boss_kind)(c, lap).checked_sub(FIRST_KIND)?;
            number(BOSSES, u32::try_from(kind).ok()?)
        };
        all.map(objects)
            .unwrap_or_default()
            .into_iter()
            .filter_map(one)
            .collect()
    }

    /// O capítulo, os chefes e os pedidos cumpridos: poucos, lidos sempre na hora.
    fn milestones(&self, c: Object) -> Vec<u32> {
        let here = self.here(c).and_then(|i| number(CHAPTERS, i));
        let requests = self.quests.as_ref().map(|q| q.done(c));
        let requests = requests.unwrap_or_default().into_iter();
        let requests = requests.filter_map(|n| number(REQUESTS, n));
        let all = here.into_iter().chain(self.beaten(c));
        all.chain(requests).collect()
    }

    /// Os capítulos desta campanha, e se dá para voltar a cada um: só aos que já passaram e que o jogo tem de onde começar.
    fn returns(&self, c: Object) -> Vec<(u32, bool)> {
        let Some(here) = self.here(c) else {
            return Vec::new();
        };
        let all = (0..).take(self.parts.len());
        let all = all.filter(|to| self.leads(here, *to));
        all.filter_map(|to| Some((number(BACK, to)?, to < here && self.begins(c, to))))
            .collect()
    }

    /// Pelo caminho do próprio jogo: quem espera a marca é avisado.
    fn raise(&self, c: Object, id: u32) -> Option<()> {
        let (group, place) = place(id);
        let at = group.checked_sub(1)? as usize;
        // Uma cópia: quem espera a marca pode mexer na lista do jogo.
        let group = self.with_groups(c, |all| all.get(at).cloned())?;
        (place < group.count).then_some(())?;
        let place = place as i32;
        if !(self.is_on)(c, group.at(), place) {
            let of = (self.group_number)(c, group.at());
            (self.raise)(c, some((self.all)(c))?, group.data(), of, place);
        }
        Some(())
    }

    /// O lugar do capítulo de agora na ordem da história.
    fn here(&self, c: Object) -> Option<u32> {
        let now = (self.chapter)(c, some((self.campaign)(c))?);
        let at = self.parts.iter().position(|p| p.id == now)?;
        u32::try_from(at).ok()
    }

    fn name(&self, n: u32) -> Option<String> {
        self.parts.get(n as usize).map(|p| shown(&p.name))
    }

    /// Dá para ir deste capítulo àquele? Só dentro da mesma campanha.
    fn leads(&self, from: u32, to: u32) -> bool {
        let part = |i: u32| self.parts.get(i as usize).map(Part::campaign);
        part(from).is_some() && part(from) == part(to)
    }

    /// O jogo tem a ficha de onde este capítulo começa? Sem ela, a troca a lê mesmo assim, e o jogo cai.
    fn begins(&self, c: Object, to: u32) -> bool {
        let part = self.parts.get(to as usize);
        part.zip(some((self.places)(c)))
            .is_some_and(|(part, at)| some((self.begin)(c, at, part.head)).is_some())
    }

    /// O começo da campanha tem uma sequência só dele, que acaba com a tela escura: quem a clareia é a entrada de uma partida nova, por onde
    /// a troca de capítulo não passa.
    fn light(&self, c: Object) {
        if let Some(fades) = some((self.fades)(c)).filter(|f| (self.is_dark)(c, *f, self.between)) {
            let none = std::ptr::null_mut();
            (self.fade_in)(c, fades, self.between, 0.5, none, none);
            tell("o capítulo começou com a tela escura: clareada");
        }
    }

    /// O jogo já pediu uma cena, e ela ainda não começou: até lá ele não grava. A troca grava, e esperaria para sempre.
    fn scene_is_due(&self, c: Object) -> bool {
        some((self.saves)(c)).is_some_and(|s| (self.save_waits)(c, s))
    }

    /// A troca de capítulo que o jogo faz no fim de cada um: guarda o que a pessoa leva e carrega o começo do outro. `again`: a sala o
    /// joga de novo.
    fn go(&self, c: Object, to: u32, again: bool) -> Option<()> {
        let part = self.parts.get(to as usize)?;
        if !self.begins(c, to) {
            return None;
        }
        let kind = self.words.class(c, &format!("{CHANGE}.Argument"))?;
        let argument = some((self.create)(c, kind))?;
        (self.fill)(c, argument, part.head, self.scene.get(argument)?);
        let state = self.words.class(c, CHANGE)?;
        for group in self.with_groups(c, <[Group]>::to_vec) {
            let of = (self.group_number)(c, group.at());
            if text(group.data()).is_some_and(|d| is_later(&d, of, &part.name, again)) {
                (self.clear)(c, group.at());
            }
        }
        (self.ask)(c, some((self.flow)(c))?, state, argument);
        Some(())
    }
}

/// Os lugares `part` de uma fila feita de grupos, um depois do outro: o grupo e o número dentro dele.
fn within(
    counts: impl Iterator<Item = u32>,
    part: Range<usize>,
) -> impl Iterator<Item = (usize, u32)> {
    let mut before = 0;
    counts.enumerate().flat_map(move |(i, count)| {
        let first = before;
        before += count as usize;
        let from = part.start.clamp(first, before) - first;
        let to = part.end.clamp(first, before) - first;
        (from as u32..to as u32).map(move |n| (i, n))
    })
}

/// O que dizer à pessoa sobre um capítulo.
fn shown(name: &str) -> String {
    let (_, chapter) = name.split_once("_chp").unwrap_or(("", name));
    let mut all = chapter.split('_').map(str::parse::<u32>);
    // Na campanha principal a primeira parte tem três capítulos, e assim por diante.
    match (name.starts_with("cp10"), all.next(), all.next()) {
        (true, Some(Ok(part @ 1..)), Some(Ok(of @ 1..))) => {
            format!("Capítulo {}", (part - 1) * 3 + of)
        }
        _ => format!("Capítulo {}", chapter.replace('_', ".")),
    }
}

/// Quando a marca de um amigo vale aqui.
#[derive(Debug, PartialEq, Eq)]
enum When {
    Past,
    Now,
    Later,
}

#[derive(Default)]
pub struct Story {
    told: Told,
    chapter: Chapter,
    began: Option<Instant>,
    /// Marcas de amigos que esperam a troca de capítulo: ela arruma as do capítulo novo.
    owed: Vec<u32>,
    slow: Slices,
    /// A sala já perguntou: a leitura anda a cada quadro.
    asked: bool,
    /// Quantas vezes a sala já voltou a um capítulo.
    time: u32,
    /// A sala acaba de voltar: as marcas de agora são o novo ponto de partida.
    came_back: bool,
    /// A troca foi pedida, e a tela do capítulo novo ainda não foi conferida.
    arriving: bool,
    /// Os capítulos que este jogo não tem de onde começar e já foram ditos, e o que ainda falta dizer à pessoa.
    no_way: Vec<u32>,
    news: Option<String>,
    /// O mesmo, para os amigos.
    apart: Option<String>,
    /// O capítulo mais adiantado de que um amigo falou, e o recusado, com a hora: quem entra ouve também os que a sala já passou.
    heard: u32,
    short: Option<(u32, i64)>,
    /// Só para as provas: as que já foram para o arquivo.
    #[cfg(debug_assertions)]
    noted: std::collections::HashSet<u32>,
}

impl Story {
    fn now(&mut self) -> i64 {
        let began = *self.began.get_or_insert_with(Instant::now);
        i64::try_from(began.elapsed().as_millis()).unwrap_or(i64::MAX)
    }

    /// Um pedaço da primeira leitura. Verdadeiro = já houve uma inteira.
    pub fn begin(&mut self, c: Object, calls: &Calls) -> bool {
        self.asked = true;
        if !self.slow.whole {
            (self.slow).step(calls.many(c), |part| calls.between(c, part));
        }
        self.slow.whole
    }

    /// As marcas ligadas, depois de [`Self::begin`].
    pub fn marks(&mut self, c: Object, calls: &Calls) -> Vec<Mark> {
        #[cfg(debug_assertions)]
        let (began, first) = (Instant::now(), self.told.is_new());
        let came_back = std::mem::take(&mut self.came_back);
        if came_back {
            // A sala começa por tudo o que já vale.
            self.slow = Slices::default();
            self.slow.last = calls.between(c, 0..calls.many(c));
        }
        let mut on = calls.milestones(c);
        on.extend(&self.slow.last);
        let mut all = self.read(on, came_back);
        for (id, _) in all.iter().filter(|(_, known)| !known) {
            let (group, n) = place(*id);
            if group == BOSSES && boss(n) == A_BOSS {
                // Com o número, o nome dele entra na lista.
                crate::arms::tell(&format!("chefe sem nome: tipo {}", FIRST_KIND + n as i32));
            }
        }
        all.extend(calls.returns(c));
        #[cfg(debug_assertions)]
        {
            if first {
                let (count, took) = (all.len(), began.elapsed());
                crate::carry::note(format!("história: {count} ligadas, lidas em {took:?}"));
            }
            // Uma vez cada.
            let new = all.iter().filter(|(id, on)| !on && self.noted.insert(*id));
            let new: Vec<u32> = new.map(|(id, _)| *id).collect();
            if !new.is_empty() {
                let groups = calls.with_groups(c, |all| -> Vec<_> {
                    all.iter().map(|g| g.name.clone()).collect()
                });
                for id in new {
                    let (group, n) = place(id);
                    let name = groups.get((group as usize).wrapping_sub(1));
                    crate::carry::note(format!("história {id} {name:?} {n}"));
                }
            }
        }
        // Sem nome: do capítulo, quem fala com a pessoa é `step`, na hora de ir; do resto, o próprio jogo.
        let one = |(id, on)| Mark {
            id,
            milestone: matches!(place(id).0, CHAPTERS | BOSSES | BACK),
            name: act(id).map_or(String::new(), |(_, who)| who),
            on,
        };
        all.into_iter().map(one).collect()
    }

    /// O que mostrar à sala das marcas ligadas agora, na vez de agora.
    fn read(&mut self, on: Vec<u32>, came_back: bool) -> Vec<(u32, bool)> {
        let now = self.time;
        let on: Vec<u32> = on.into_iter().map(|id| in_time(id, now)).collect();
        let mut all = Vec::new();
        if came_back {
            // As da vez anterior deixam de valer. As de agora já estavam aqui, menos o capítulo: é ele que chama os amigos.
            let old = |id| !is_alone(place(id).0) && time(id) != now;
            all.extend(self.told.lose(old).into_iter().map(|id| (id, false)));
            let given = on.iter().filter(|id| place(**id).0 != CHAPTERS);
            given.for_each(|id| self.told.given(*id));
        }
        all.extend(self.told.read(on));
        all
    }

    /// Um amigo tem esta marca. Falso = aqui não há como.
    pub fn raise(&mut self, c: Object, calls: &Calls, id: u32) -> bool {
        let (group, n) = place(id);
        if group == BACK {
            let here = calls.here(c).filter(|here| calls.leads(*here, n));
            return (here.is_none() || calls.begins(c, n)) && self.go_back(here, n);
        }
        self.told.given(id);
        if group == BOSSES {
            // O corpo dele cai pela sala, e o que ele abre está nas outras marcas: esta só conta à pessoa.
            return true;
        }
        if group == REQUESTS {
            return calls.quests.as_ref().is_ok_and(|q| q.close(c, n));
        }
        let when = time(id);
        if group == CHAPTERS {
            let known = when < self.time;
            let here = calls.here(c).filter(|here| !known && calls.leads(*here, n));
            // Quem já está nele não precisa de troca.
            let fine = here.is_some_and(|here| here == n || calls.begins(c, n));
            if here.is_some() {
                self.hear(chapter_at(when, n), fine);
            }
            if fine {
                let now = self.now();
                self.chapter.friend_at(chapter_at(when, n), now);
            }
            return fine || known;
        }
        match self.sort(id) {
            When::Past => true,
            When::Later => {
                self.owed.push(id);
                true
            }
            When::Now => calls.raise(c, id).is_some(),
        }
    }

    /// Esta marca vale agora? As de antes de uma volta, não, e as de um capítulo a que ainda se vai esperam por ele.
    fn sort(&self, id: u32) -> When {
        let aim = self.chapter.aim().map(|to| chapter_split(to).0);
        match time(id) {
            t if t < aim.unwrap_or(self.time) => When::Past,
            t if aim.is_some() || t > self.time => When::Later,
            _ => When::Now,
        }
    }

    /// Quem hospeda quer a sala de volta no capítulo `to`; está em `here`. Os amigos vão quando o jogo daqui chegar lá.
    fn go_back(&mut self, here: Option<u32>, to: u32) -> bool {
        let fine = here.is_some_and(|here| to < here) && self.time < LAST_TIME;
        if fine {
            let now = self.now();
            self.chapter.go_back(chapter_at(self.time + 1, to), now);
        }
        fine
    }

    /// Onde o jogo está, na conta de quem está indo para algum lugar. Chegou: começa a vez nova.
    fn arrive(&mut self, here: Option<u32>, now: i64) -> Go {
        let when = self
            .chapter
            .aim()
            .map_or(self.time, |to| chapter_split(to).0);
        // Quem volta só chega depois de o jogo trocar de capítulo; quem já está nele fica onde está.
        let go = (self.chapter).step(here.map(|n| chapter_at(when, n)), now);
        if go == Go::Stay && !self.chapter.is_going() && when != self.time {
            self.time = when;
            self.came_back = true;
        }
        go
    }

    /// Um amigo falou deste capítulo. `fine`: dá para ir a ele.
    fn hear(&mut self, at: u32, fine: bool) {
        self.heard = self.heard.max(at);
        if !fine && at == self.heard {
            self.short = Some((at, self.now()));
        }
    }

    /// O capítulo recusado, se depois de um tempo a sala continua nele, e não era só um dos que ela já passou.
    fn left_out(&mut self, now: i64) -> Option<u32> {
        let (at, _) = self.short.take_if(|(_, since)| now - *since >= SURE_MS)?;
        (at == self.heard).then_some(chapter_split(at).1)
    }

    /// O capítulo a que este jogo não pôde ir, para a sala.
    pub fn apart(&mut self) -> Option<String> {
        self.apart.take()
    }

    /// Este jogo não tem de onde começar o capítulo da sala: a pessoa fica onde está, e nada mais espera por ele. Dito uma vez.
    fn cannot(&mut self, n: u32, name: Option<String>) {
        if self.no_way.contains(&n) {
            return;
        }
        self.no_way.push(n);
        self.apart.clone_from(&name);
        self.news = name.map(|name| {
            format!("Seu jogo não consegue abrir o {name}, onde a sala está. Você fica onde está e se junta à sala no próximo capítulo.")
        });
    }

    /// Um amigo já fez isto, e aqui ainda não vale?
    pub fn waits(&self, id: u32) -> bool {
        matches!(place(id).0, CHAPTERS | BACK) && self.chapter.is_going() || self.owed.contains(&id)
    }

    /// Um quadro de jogo. `free`: dá para trocar de capítulo agora. Devolve o que dizer à pessoa.
    pub fn step(&mut self, c: Object, calls: &Calls, free: bool) -> Option<String> {
        let now = self.now();
        if let Some(n) = self.left_out(now)
            && calls.here(c) != Some(n)
        {
            self.cannot(n, calls.name(n));
            return self.news.take();
        }
        if self.asked {
            (self.slow).step(calls.many(c), |part| calls.between(c, part));
        }
        if !self.chapter.is_going() {
            // O que esperava o capítulo certo.
            for id in std::mem::take(&mut self.owed) {
                match self.sort(id) {
                    When::Past => {}
                    When::Later => self.owed.push(id),
                    When::Now => _ = calls.raise(c, id),
                }
            }
            return None;
        }
        let free = free && !calls.scene_is_due(c);
        let here = free.then(|| calls.here(c)).flatten();
        let went = self.arrive(here, now);
        if self.arriving && here.is_some() && !self.chapter.is_going() {
            self.arriving = false;
            calls.light(c);
        }
        match went {
            Go::Stay => None,
            Go::To(to) => {
                let (when, n) = chapter_split(to);
                // A pessoa pode ter carregado outro save, até de outra campanha, desde o pedido.
                if !(here.is_some_and(|here| calls.leads(here, n)) && calls.begins(c, n)) {
                    self.chapter.forget();
                    self.cannot(n, calls.name(n));
                    return self.news.take();
                }
                let done = calls.go(c, n, when > self.time);
                self.arriving = done.is_some();
                #[cfg(debug_assertions)]
                crate::carry::note(format!("capítulo: de {here:?} para {n}, pedido {done:?}"));
                done.and(calls.name(n))
                    .map(|n| format!("A sala está no {n}: você vai para lá com o que tem."))
            }
            Go::Stuck(to) => {
                self.apart = calls.name(chapter_split(to).1);
                (self.apart.as_ref())
                    .map(|n| format!("Não foi possível levar você ao {n}, onde a sala está."))
            }
        }
    }

    pub fn forget(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_story_mark_has_one_number_in_every_computer() {
        let id = number(12, 345).unwrap();
        assert!(is_story(id) && place(id) == (12, 345));
        assert!(number(8191, 3).is_none() && number(1, 65_536).is_none());
        // Sem volta nenhuma, os números são os mesmos de um conector mais velho.
        assert_eq!(id, STORY | 12 << 16 | 345);
        assert_eq!(in_time(id, 0), id);
        let again = in_time(id, 3);
        assert_eq!((place(again), time(again)), ((12, 345), 3));
        for alone in [BOSSES, REQUESTS, BACK] {
            let id = number(alone, 5).unwrap();
            assert_eq!((in_time(id, 2), time(id)), (id, 0));
        }
        assert!(!is_story(537_659_132) && !is_story(2_850_283_630));
    }

    #[test]
    fn the_marks_are_read_a_little_in_each_frame() {
        let of = |part| within([3, 0, 4].into_iter(), part).collect::<Vec<_>>();
        assert_eq!(of(0..7).len(), 7);
        assert_eq!(of(2..5), [(0, 2), (2, 0), (2, 1)]);
        assert_eq!(of(7..9), []);
    }

    #[test]
    fn a_beaten_boss_is_told_by_name() {
        let gigante = number(BOSSES, 6).unwrap();
        assert!(is_story(gigante));
        assert_eq!(act(gigante), Some((Act::Boss, "El Gigante".into())));
        assert_eq!(act(number(BOSSES, 40).unwrap()).unwrap().1, "um chefe");
        assert_eq!(act(number(12, 6).unwrap()), None);
    }

    #[test]
    fn each_one_keeps_their_lessons_and_papers() {
        for own in ["Tutorial", "RichTutorialEnd", "File", "FileRead", "Test"] {
            assert!(!is_shared(own), "{own}");
        }
        assert!(is_shared("Chapter") && is_shared("EventTimelineEnd"));
    }

    #[test]
    fn a_chapter_knows_where_it_begins() {
        let all = |t: &[&str]| -> Vec<(String, i64)> {
            (1..).zip(t).map(|(i, n)| ((*n).to_string(), i)).collect()
        };
        let parts = parts(
            &all(&[
                "Chp01",
                "cp10_chp2_1",
                "cp10_chp1_1",
                "cp10_chpx_1",
                "cp12_chp1_1",
            ]),
            &all(&["Campaign1001_Chp1_1_Head", "Campaign1001_Chp2_1_Head"]),
        );
        let seen: Vec<_> = parts
            .iter()
            .map(|p| (p.name.as_str(), p.id, p.head))
            .collect();
        assert_eq!(seen, [("cp10_chp1_1", 3, 1), ("cp10_chp2_1", 2, 2)]);
        assert_eq!(shown("cp10_chp2_1"), "Capítulo 4");
        assert_eq!(shown("cp10_chp5_4"), "Capítulo 16");
        assert_eq!(shown("cp10_chp0_1"), "Capítulo 0.1");
        assert_eq!(shown("cp11_chp2_1"), "Capítulo 2.1");
    }

    #[test]
    fn who_goes_back_leaves_what_is_ahead() {
        let back = "cp10_chp2_1";
        let later = |group, n| is_later(group, n, back, false);
        assert!(later("Chapter", 202) && later("PurposeStart", 301));
        assert!(!later("Chapter", 201) && !later("Chapter", 103));
        assert!(!later("Location", 501), "os lugares valem para tudo");
        // Para jogá-lo de novo, também o que é dele.
        assert!(is_later("Chapter", 201, back, true));
        assert!(!is_later("Chapter", 103, back, true));
    }

    #[test]
    fn the_host_takes_the_room_back_and_the_story_starts_again_from_there() {
        let chapter = |time, n| in_time(number(CHAPTERS, n).unwrap(), time);
        let mark = |time, n| in_time(number(9, n).unwrap(), time);
        // Quem hospeda está no 5, já passou por uma marca, e escolhe o 2.
        let mut host = Story::default();
        host.read(vec![chapter(0, 5), mark(0, 40)], false);
        assert!(!host.go_back(Some(5), 5) && !host.go_back(Some(5), 6));
        assert!(!host.go_back(None, 2), "sem partida");
        assert!(host.go_back(Some(5), 2));
        let now = host.now();
        assert_eq!(host.arrive(Some(5), now), Go::To(chapter_at(1, 2)), "já");
        assert_eq!(host.sort(mark(0, 41)), When::Past);
        // Enquanto não chega, os amigos não são chamados.
        let seen = host.read(vec![chapter(0, 5)], false);
        assert_eq!(seen, [(chapter(0, 5), true)]);
        assert_eq!(host.arrive(Some(2), now), Go::Stay);
        assert!(host.came_back && host.time == 1);
        // O capítulo é a novidade; as marcas que ficaram ligadas, não; e as da vez anterior se apagam.
        let base = vec![chapter(0, 2), mark(0, 7)];
        let mut first = host.read(base.clone(), true);
        first.sort_unstable();
        let mut wanted = [
            (chapter(0, 5), false),
            (mark(0, 40), false),
            (chapter(1, 2), false),
            (mark(1, 7), true),
        ];
        wanted.sort_unstable();
        assert_eq!(first, wanted);
        assert!(host.read(base, false).contains(&(chapter(1, 2), true)));
        // A mesma marca, feita de novo, é novidade outra vez.
        let again = vec![chapter(0, 2), mark(0, 40)];
        assert!(host.read(again, false).contains(&(mark(1, 40), false)));

        // O amigo, no 5: o que chega antes do capítulo espera, e o que é da vez anterior não entra.
        let mut friend = Story::default();
        assert_eq!(friend.sort(mark(1, 7)), When::Later);
        friend.chapter.friend_at(chapter_at(1, 2), 0);
        assert_eq!(friend.sort(mark(0, 41)), When::Past);
        assert_eq!(friend.sort(mark(1, 7)), When::Later);
        assert_eq!(friend.arrive(Some(5), 10_000), Go::To(chapter_at(1, 2)));
        assert_eq!(friend.arrive(Some(2), 20_000), Go::Stay);
        assert_eq!(friend.sort(mark(1, 7)), When::Now);
        assert_eq!(friend.sort(mark(0, 41)), When::Past);
    }

    #[test]
    fn a_chapter_the_game_cannot_begin_is_told_once_and_holds_nobody() {
        let mut s = Story::default();
        s.chapter.friend_at(0, 0);
        assert!(s.chapter.is_going());
        s.chapter.forget();
        s.cannot(0, Some("Capítulo 0.1".into()));
        assert!(s.news.take().unwrap().contains("Capítulo 0.1"));
        s.cannot(0, Some("Capítulo 0.1".into()));
        assert_eq!(s.news, None, "a sala pede de novo, e a pessoa já sabe");
        // Nada espera por ele, e o capítulo seguinte da sala vale.
        assert!(!s.waits(number(CHAPTERS, 0).unwrap()));
        assert_eq!(s.sort(number(9, 7).unwrap()), When::Now);
        s.chapter.friend_at(1, 0);
        assert_eq!(s.arrive(Some(5), 10_000), Go::To(1));
    }

    #[test]
    fn who_enters_is_left_out_only_of_where_the_room_is_now() {
        let mut s = Story::default();
        // A sala já passou pelo 0, que não tem começo, e está no 5.
        s.hear(chapter_at(0, 0), false);
        s.hear(chapter_at(0, 5), true);
        let later = s.now() + SURE_MS;
        assert_eq!(s.left_out(later), None);
        assert_eq!(s.left_out(later), None, "não volta a perguntar");
        // Na mesma ordem trocada, também não.
        s.hear(chapter_at(0, 0), false);
        assert_eq!(s.short, None);
        // A sala voltou ao 0: agora é nele que ela está.
        s.hear(chapter_at(1, 0), false);
        assert_eq!(s.left_out(0), None, "ainda pode chegar outro");
        assert_eq!(s.left_out(later + SURE_MS), Some(0));
        s.cannot(0, Some("Capítulo 0.1".into()));
        assert_eq!(s.apart().as_deref(), Some("Capítulo 0.1"));
        assert_eq!(s.apart(), None);
    }

    #[test]
    fn what_comes_with_a_new_chapter_waits_for_it() {
        let mut s = Story::default();
        s.chapter.friend_at(3, 0);
        assert!(s.waits(number(CHAPTERS, 3).unwrap()));
        s.owed.push(number(4, 9).unwrap());
        assert!(s.waits(number(4, 9).unwrap()) && !s.waits(number(4, 8).unwrap()));
        s.forget();
        assert!(!s.waits(number(4, 9).unwrap()));
    }
}

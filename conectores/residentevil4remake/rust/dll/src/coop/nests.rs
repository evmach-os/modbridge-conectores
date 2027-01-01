//! As fichas de onde os inimigos do mapa nascem (`CharacterSpawnParam`), uma por número. Quem cria um grupo, uma onda ou um reforço só mexe na
//! ficha e a autoriza (`permitSpawn`); o jogo faz o resto. Algumas mudam de lugar antes disso: o reforço surge longe da câmera, a aranha sai
//! de um corpo, o inseto sai do ninho. Aqui se guarda como cada uma estava quando foi autorizada, e se faz o mesmo na ficha daqui quando o
//! inimigo nasceu no jogo de um amigo.
//!
//! O código do jogo não é trocado: a lista das fichas da área (umas cem) é lida a cada quadro, e o jogo leva vários para criar um corpo.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use mb_coop::{Nest, Summoned};
use mb_loader::memory::{Memory, ProcessMemory};
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::list::by_number;
use mb_re_types::object::{Family, Four, Slot, function, some};

use super::tell;
use crate::link::{turn, yaw};

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type GetStatic = extern "system-unwind" fn(Object) -> Object;
type Is = extern "system-unwind" fn(Object, Object) -> bool;
type Has = extern "system-unwind" fn(Object, Object, i32) -> bool;
type Set = extern "system-unwind" fn(Object, Object, bool);
type Number = extern "system-unwind" fn(Object, Object) -> i32;
type Saved = extern "system-unwind" fn(Object, Object, Object, bool) -> Object;
type Where = extern "system-unwind" fn(*mut Four, Object, Object) -> *mut Four;
type Place = extern "system-unwind" fn(Object, Object, *const Four);
type Hand = extern "system-unwind" fn(Object, Object, Object);

const MANAGER: &str = "chainsaw.CharacterManager";
const SHEET: &str = "chainsaw.CharacterSpawnParam";
/// A de qualquer inimigo.
const FOE: &str = "chainsaw.EnemySpawnParam";
/// O aldeão, e quem mais usa as armas dele ou solta um parasita.
const VILLAGER: &str = "chainsaw.Ch1c0SpawnParamCommon";
const SPIDER: &str = "chainsaw.Ch1e0z0SpawnParam";
const REGENERATOR: &str = "chainsaw.Ch1d4z0SpawnParam";

/// `CharacterSpawnParam.SpawnStatusFlag`: autorizada, já no mundo, e sem valer (derrotado, ou com a cena desligada).
const PERMITTED: i32 = 1;
const READY: i32 = 2;
const ACTIVE: i32 = 4;
const OVER: i32 = 8;
/// O regenerador que persegue espera a pessoa daqui entrar na área dele. A pedido de um amigo, essa espera sai por este tempo.
const GATE: Duration = Duration::from_secs(10);

/// Ainda não dá: o amigo pede de novo a cada dois segundos, e o registro diz cada motivo uma vez.
fn later(code: u32, why: &'static str) -> Summoned {
    static TOLD: Mutex<BTreeMap<u32, &str>> = Mutex::new(BTreeMap::new());
    let mut told = TOLD.lock().unwrap_or_else(PoisonError::into_inner);
    if told.insert(code, why) != Some(why) {
        tell(&format!(
            "um amigo fez nascer {code:#010x}, e aqui ainda não dá: {why}"
        ));
    }
    Summoned::Later
}

/// O que vale num campo que veio de outro computador.
#[derive(Clone, Debug, PartialEq)]
enum Fits {
    /// O nome de um papel, já em número: o jogo procura e, se não achar, não faz nada.
    Any,
    /// Um dos valores que o jogo conhece.
    One(Vec<u32>),
    /// Uma conta entre estes dois.
    Between(f32, f32),
}

impl Fits {
    fn has(&self, value: u32) -> bool {
        match self {
            Self::Any => true,
            Self::One(all) => all.contains(&value),
            Self::Between(from, to) => (*from..=*to).contains(&f32::from_bits(value)),
        }
    }
}

/// Um campo da ficha que muda antes de ela ser autorizada.
struct Part {
    key: &'static str,
    of: Family,
    slot: Slot,
    fits: Fits,
}

/// Uma área que se deixou de exigir: o número da ficha, o objeto dela e o valor que tinha.
struct Gate {
    code: u32,
    sheet: usize,
    kind: u32,
    since: Instant,
}

/// Uma ficha autorizada: qual objeto era, se já estava no mundo, e como estava.
struct Seen {
    sheet: usize,
    active: bool,
    birth: Nest,
}

impl Seen {
    /// O que se guardou ainda é deste nascimento? A área que recarrega traz outro objeto com o mesmo número, e quem saiu do mundo pode
    /// nascer de novo noutro lugar, sem a ficha deixar de estar autorizada.
    fn holds(&mut self, sheet: usize, status: i32) -> bool {
        let active = status & ACTIVE != 0;
        let left = std::mem::replace(&mut self.active, active) && !active;
        status & PERMITTED != 0 && self.sheet == sheet && !left
    }
}

/// Alguém que tiramos do mundo: o objeto da ficha, e se já foi chamado de volta.
struct Barred {
    sheet: usize,
    back: bool,
}

impl Barred {
    /// O que fazer com ele: `sheet` = o objeto de agora com o número dele, o estado, e se a cena está desligada.
    fn next(&self, sheet: Option<(usize, i32, bool)>) -> Next {
        match sheet {
            // A área fechou ou recarregou: a ficha nova vem sem a marca.
            None => Next::Forget,
            Some((at, ..)) if at != self.sheet => Next::Forget,
            // O próprio jogo o trouxe.
            Some((_, status, _)) if status & OVER == 0 => Next::Forget,
            // Com a cena desligada, ele volta quando ela ligar.
            Some((_, _, off)) if self.back && !off => Next::Admit,
            Some(_) => Next::Wait,
        }
    }
}

#[derive(Debug, PartialEq)]
enum Next {
    Wait,
    Admit,
    Forget,
}

/// Quem está fora do mundo por nossa conta. Fica fora do [`Nests`] porque o save também o lê.
static BARRED: Mutex<BTreeMap<u32, Barred>> = Mutex::new(BTreeMap::new());
static EXIT: OnceLock<Exit> = OnceLock::new();

fn barred() -> MutexGuard<'static, BTreeMap<u32, Barred>> {
    BARRED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// O jogo vai gravar os inimigos: ninguém pode estar fora do mundo por nossa conta. Quem ainda sobrar sai de novo depois.
pub fn before_save(c: Object) {
    let Some(exit) = EXIT.get().filter(|_| !barred().is_empty()) else {
        return;
    };
    barred().values_mut().for_each(|one| one.back = true);
    exit.settle(c);
}

/// O caminho do jogo para tirar alguém vivo do mundo e trazê-lo de volta.
#[derive(Clone, Copy)]
struct Exit {
    all: GetStatic,
    sheets: Get,
    status: Number,
    off: Is,
    bar: Set,
}

impl Exit {
    fn find(types: &Db) -> Result<Self, String> {
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                all: function(types, MANAGER, "get_Instance", &[])?,
                sheets: function(types, MANAGER, "get_CharacterSpawnParamDB", &[])?,
                status: function(types, SHEET, "get_StatusFlag", &[])?,
                off: function(types, SHEET, "get_IsUpdateDisabled", &[])?,
                bar: function(types, SHEET, "invalidateSpawn", &["System.Boolean"])?,
            })
        }
    }

    fn sheets(&self, c: Object) -> Vec<(u32, Object)> {
        let sheets = some((self.all)(c)).and_then(|all| some((self.sheets)(c, all)));
        sheets.map_or_else(Vec::new, by_number)
    }

    fn retire(&self, c: Object, code: u32) -> bool {
        let sheets = self.sheets(c);
        let Some((_, sheet)) = sheets.iter().find(|(n, _)| *n == code) else {
            return false;
        };
        if !may_leave((self.status)(c, *sheet)) || (self.off)(c, *sheet) {
            return false;
        }
        let sheet_at = sheet.addr();
        let one = Barred {
            sheet: sheet_at,
            back: false,
        };
        barred().insert(code, one);
        (self.bar)(c, *sheet, true);
        tell(&format!(
            "fora do mundo até quem hospeda o ter: {code:#010x}"
        ));
        true
    }

    fn settle(&self, c: Object) {
        if barred().is_empty() {
            return;
        }
        let sheets = self.sheets(c);
        let mut admitted = Vec::new();
        barred().retain(|code, one| {
            let sheet = sheets.iter().find(|(n, _)| n == code).map(|(_, s)| *s);
            let now = sheet.map(|s| (s.addr(), (self.status)(c, s), (self.off)(c, s)));
            let next = one.next(now);
            match next {
                Next::Wait => {}
                Next::Admit => admitted.extend(sheet.map(|s| (*code, s))),
                Next::Forget => tell(&format!(
                    "o jogo trouxe {code:#010x} de volta, ou fechou a área dele"
                )),
            }
            next == Next::Wait
        });
        // Fora da trava: o jogo pode fazer muita coisa aqui dentro.
        for (code, sheet) in admitted {
            (self.bar)(c, sheet, false);
            tell(&format!("de volta ao mundo: {code:#010x}"));
        }
    }
}

pub struct Nests {
    all: GetStatic,
    ready: Has,
    active: Has,
    sheets: Get,
    known: Get,
    eliminated: Is,
    saved: Saved,
    beaten: Is,
    id: Get,
    off: Is,
    home: Number,
    status: Number,
    permit: Set,
    owner: Get,
    transform: Get,
    at: Where,
    faces: Where,
    place: Place,
    turn: Place,
    parts: Vec<Part>,
    spider: Family,
    target: Get,
    set_target: Hand,
    regenerator: Family,
    /// A área em que a pessoa tem de entrar, e o tipo dela: zero = nenhuma.
    chase: [Slot; 2],
    exit: Exit,
    seen: RefCell<HashMap<u32, Seen>>,
    gates: RefCell<Vec<Gate>>,
}

impl Nests {
    pub fn find(types: &Db) -> Result<Self, String> {
        const OBJECT: &str = "via.GameObject";
        const PLACE: &str = "via.Transform";
        const SAVED: &str = "chainsaw.CharacterBackup";
        let one = |name: &str| {
            let all = types.constants(name);
            Fits::One(all.into_iter().map(|(_, n)| n as u32).collect())
        };
        let rate = Fits::Between(0.0, 100.0);
        let part = |key, class, field: &str, fits| -> Result<Part, String> {
            Ok(Part {
                key,
                of: Family::of(types, class)?,
                slot: Slot::of(types, class, field)?,
                fits,
            })
        };
        let kind = |name: &str| format!("chainsaw.character.ch1c0z0.{name}");
        let rates = |name: &str| format!("<SpawnController{name}Rate>k__BackingField");
        // Antes das funções: a do motor que só ganha endereço com o jogo aberto não pode esconder um campo de nome errado da prova sem o jogo.
        let parts = vec![
            part("papel", FOE, "_RolePatternHash", Fits::Any)?,
            part("vida", SHEET, &rates("HitPoint"), rate.clone())?,
            part("susto", SHEET, &rates("WinceResist"), rate.clone())?,
            part("queda", SHEET, &rates("StoppingResist"), rate)?,
            part(
                "parasita",
                VILLAGER,
                "_ParasiteSetting",
                one(&kind("ParasiteSettingDef")),
            )?,
            part(
                "chance",
                VILLAGER,
                "_ParasiteAppearanceProbability",
                Fits::Between(0.0, 100.0),
            )?,
            part("arma", VILLAGER, "_EquipWeapon", one(&kind("EquipWeapon")))?,
            part(
                "outra",
                VILLAGER,
                "_SubWeapon",
                one(&kind("SubEquipWeapon")),
            )?,
        ];
        let [spider, regenerator] = [SPIDER, REGENERATOR].map(|of| Family::of(types, of));
        let (spider, regenerator) = (spider?, regenerator?);
        let chase = [
            Slot::of(types, REGENERATOR, "_ForeverChaseArea")?,
            Slot::of(types, "chainsaw.CharacterAreaSetting", "_AreaType")?,
        ];
        let exit = Exit::find(types)?;
        _ = EXIT.set(exit);
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                all: function(types, MANAGER, "get_Instance", &[])?,
                ready: function(types, MANAGER, "isReady", &[])?,
                active: function(types, MANAGER, "isActive", &[])?,
                sheets: function(types, MANAGER, "get_CharacterSpawnParamDB", &[])?,
                known: function(types, MANAGER, "get_CharacterContextDB", &[])?,
                eliminated: function(types, "chainsaw.CharacterContext", "get_IsEliminated", &[])?,
                saved: function(types, MANAGER, "getBackupData", &[])?,
                beaten: function(types, SAVED, "get_IsEliminated", &[])?,
                id: function(types, SHEET, "get_ContextID", &[])?,
                off: function(types, SHEET, "get_IsUpdateDisabled", &[])?,
                home: function(types, SHEET, "get_StageID", &[])?,
                status: function(types, SHEET, "get_StatusFlag", &[])?,
                permit: function(types, SHEET, "permitSpawn", &[])?,
                owner: function(types, "via.Component", "get_GameObject", &[])?,
                transform: function(types, OBJECT, "get_Transform", &[])?,
                at: function(types, PLACE, "get_Position", &[])?,
                faces: function(types, PLACE, "get_Rotation", &[])?,
                place: function(types, PLACE, "set_Position", &[])?,
                turn: function(types, PLACE, "set_Rotation", &[])?,
                parts,
                spider,
                target: function(types, SPIDER, "get_TargetSpawnParamGameObject", &[])?,
                set_target: function(types, SPIDER, "set_TargetSpawnParamGameObject", &[])?,
                regenerator,
                chase,
                seen: RefCell::default(),
                exit,
                gates: RefCell::default(),
            })
        }
    }

    fn sheets(&self, c: Object) -> Vec<(u32, Object)> {
        let sheets = some((self.all)(c)).and_then(|all| some((self.sheets)(c, all)));
        sheets.map_or_else(Vec::new, by_number)
    }

    /// Um quadro com a sala aberta: guarda as fichas que acabaram de ser autorizadas, e esquece as que voltaram a esperar.
    pub fn look(&self, c: Object) {
        let sheets = self.sheets(c);
        let mut seen = self.seen.borrow_mut();
        seen.retain(|code, _| sheets.iter().any(|(n, _)| n == code));
        for (code, sheet) in &sheets {
            let (status, id) = ((self.status)(c, *sheet), *sheet as usize);
            if seen.get_mut(code).is_some_and(|s| s.holds(id, status)) {
                continue;
            }
            seen.remove(code);
            if status & PERMITTED != 0
                && let Some(birth) = self.read(c, *sheet, &sheets)
            {
                let active = status & ACTIVE != 0;
                seen.insert(
                    *code,
                    Seen {
                        sheet: id,
                        active,
                        birth,
                    },
                );
            }
        }
        drop(seen);
        self.close(c, &sheets, false);
    }

    /// Fim da sala: o que se deixou de exigir volta a valer.
    pub fn end(&self) {
        self.seen.borrow_mut().clear();
        // Fora da partida não se mexe em ficha nenhuma: [`Self::settle`] os devolve assim que ela seguir.
        barred().values_mut().for_each(|one| one.back = true);
    }

    pub fn close_all(&self, c: Object) {
        self.settle(c);
        if !self.gates.borrow().is_empty() {
            self.close(c, &self.sheets(c), true);
        }
    }

    /// Como a ficha deste estava ao ser autorizada. Quem já estava no mundo antes da sala: como ela está agora, que é onde ele nasceu.
    pub fn birth(&self, c: Object, code: u32) -> Option<Nest> {
        if let Some(seen) = self.seen.borrow().get(&code) {
            return Some(seen.birth.clone());
        }
        let sheets = self.sheets(c);
        let (_, sheet) = sheets.iter().find(|(n, _)| *n == code)?;
        self.read(c, *sheet, &sheets)
    }

    pub fn nest(&self, c: Object, code: u32) -> Option<[f32; 3]> {
        let sheets = self.sheets(c);
        let (_, sheet) = sheets.iter().find(|(n, _)| *n == code)?;
        let [x, y, z, _] = self.stands(c, *sheet)?[0].0;
        Some([x, y, z])
    }

    fn stands(&self, c: Object, sheet: Object) -> Option<[Four; 2]> {
        let transform = some((self.transform)(c, some((self.owner)(c, sheet))?))?;
        let (mut at, mut faces) = (Four([0.0; 4]), Four([0.0; 4]));
        (self.at)(&mut at, c, transform);
        (self.faces)(&mut faces, c, transform);
        Some([at, faces])
    }

    fn read(&self, c: Object, sheet: Object, all: &[(u32, Object)]) -> Option<Nest> {
        let [at, faces] = self.stands(c, sheet)?;
        let mine = self.parts.iter().filter(|p| p.of.has(sheet));
        let mut words: Vec<_> = mine
            .filter_map(|p| Some((p.key, ProcessMemory.u32(p.slot.at(sheet)?)?)))
            .collect();
        // A aranha sabe de que corpo saiu: o número da ficha dele.
        if self.spider.has(sheet)
            && let Some(target) = some((self.target)(c, sheet))
            && let Some((code, _)) = (all.iter()).find(|(_, s)| (self.owner)(c, *s) == target)
        {
            words.push(("de", *code));
        }
        let [x, y, z, _] = at.0;
        Some(Nest {
            at: [x, y, z],
            yaw: yaw(faces.0),
            place: (self.home)(c, sheet).to_string(),
            sheet: write(&words),
        })
    }

    /// Tira do mundo um inimigo vivo, como o jogo faz ao desligar a cena de uma ficha: ele guarda a vida e o lugar, apaga o corpo e deixa de
    /// contá-lo, sem morte. A marca é da ficha, e não vai para o save. Falso = agora não dá.
    pub fn retire(&self, c: Object, code: u32) -> bool {
        // Sem a nossa função em volta do save, ele poderia ser gravado com alguém fora do mundo.
        super::terms::may_save() && self.exit.retire(c, code)
    }

    /// Chama de volta quem tiramos: o jogo cria o corpo outra vez, com o que guardou. Quem não tiramos fica como está.
    pub fn admit(&self, code: u32) {
        if let Some(one) = barred().get_mut(&code) {
            one.back = true;
        }
    }

    /// A cada quadro, com ou sem sala: quem foi chamado volta assim que o jogo deixar.
    pub fn settle(&self, c: Object) {
        self.exit.settle(c);
    }

    /// Faz nascer o inimigo deste número, pela ficha dele, como ela estava no jogo do amigo.
    pub fn summon(&self, c: Object, code: u32, birth: Option<&Nest>) -> Result<Summoned, String> {
        let all = some((self.all)(c)).ok_or("não há partida aberta")?;
        let known = some((self.known)(c, all)).map_or_else(Vec::new, by_number);
        if let Some((_, who)) = known.into_iter().find(|(n, _)| *n == code) {
            return Ok(if (self.eliminated)(c, who) {
                Summoned::Fallen
            } else {
                Summoned::Comes
            });
        }
        let sheets = self.sheets(c);
        let Some((_, sheet)) = sheets.iter().find(|(n, _)| *n == code).copied() else {
            return Ok(later(code, "a ficha dele não está carregada"));
        };
        // Só o que o jogo guardou diz que ele foi derrotado: a ficha também deixa de valer com a cena desligada.
        let id = some((self.id)(c, sheet)).ok_or("a ficha dele não tem número")?;
        let saved = some((self.saved)(c, all, id, false));
        if saved.is_some_and(|saved| (self.beaten)(c, saved)) {
            return Ok(Summoned::Fallen);
        }
        let home = (self.home)(c, sheet);
        let open = home <= 0 || (self.ready)(c, all, home) && (self.active)(c, all, home);
        let status = (self.status)(c, sheet);
        let off = (self.off)(c, sheet);
        if !open || off || status & OVER != 0 {
            let why = match (open, off) {
                (false, _) => "a área dele não está aberta",
                (_, true) => "a cena dele está desligada",
                _ => "a ficha dele não vale agora",
            };
            return Ok(later(code, why));
        }
        if status & ACTIVE == 0 {
            self.open(code, sheet);
        }
        // O jogo daqui já o autorizou: é o mesmo, e fica como está.
        if status & PERMITTED == 0 {
            if let Some(birth) = birth {
                self.prepare(c, sheet, birth, &sheets);
            }
            (self.permit)(c, sheet, true);
        }
        Ok(Summoned::Comes)
    }

    fn prepare(&self, c: Object, sheet: Object, birth: &Nest, all: &[(u32, Object)]) {
        let owner = some((self.owner)(c, sheet));
        if let Some(transform) = owner.and_then(|o| some((self.transform)(c, o))) {
            let [x, y, z] = birth.at;
            (self.place)(c, transform, &Four([x, y, z, 0.0]));
            (self.turn)(c, transform, &turn(birth.yaw));
        }
        for (key, value) in words(&birth.sheet) {
            if key == "de" && self.spider.has(sheet) {
                let from = all.iter().find(|(n, _)| *n == value);
                if let Some(from) = from.and_then(|(_, s)| some((self.owner)(c, *s))) {
                    (self.set_target)(c, sheet, from);
                }
                continue;
            }
            let part = self.parts.iter().find(|p| p.key == key);
            let Some(part) = part.filter(|p| p.of.has(sheet) && p.fits.has(value)) else {
                tell(&format!(
                    "ficha de um amigo: {key}={value:x} não serve aqui"
                ));
                continue;
            };
            if let Some(at) = part.slot.at(sheet) {
                ProcessMemory.write(at, &value.to_le_bytes());
            }
        }
    }

    /// Onde fica o tipo da área que o regenerador espera.
    fn gate(&self, sheet: Object) -> Option<u64> {
        let [area, kind] = &self.chase;
        kind.at(area.get(sheet)?)
    }

    fn open(&self, code: u32, sheet: Object) {
        if !self.regenerator.has(sheet) {
            return;
        }
        let mut gates = self.gates.borrow_mut();
        if let Some(gate) = gates.iter_mut().find(|g| g.code == code) {
            gate.since = Instant::now();
            return;
        }
        let Some(at) = self.gate(sheet) else {
            return;
        };
        if let Some(kind) = ProcessMemory.u32(at).filter(|k| *k != 0)
            && ProcessMemory.write(at, &0u32.to_le_bytes())
        {
            gates.push(Gate {
                code,
                sheet: sheet.addr(),
                kind,
                since: Instant::now(),
            });
        }
    }

    /// Devolve a área de quem já nasceu, ou esperou demais.
    fn close(&self, c: Object, sheets: &[(u32, Object)], all: bool) {
        self.gates.borrow_mut().retain(|gate| {
            let sheet = sheets.iter().find(|(n, _)| *n == gate.code);
            // Outra ficha no lugar dela: a cena mudou, e a nova já veio inteira.
            let Some((_, sheet)) = sheet.filter(|(_, s)| s.addr() == gate.sheet) else {
                return false;
            };
            let waits = (self.status)(c, *sheet) & ACTIVE == 0 && gate.since.elapsed() < GATE;
            if waits && !all {
                return true;
            }
            if let Some(at) = self.gate(*sheet) {
                ProcessMemory.write(at, &gate.kind.to_le_bytes());
            }
            false
        });
    }

    /// Só para as provas: com `fichas.txt` ao lado do arquivo de `MODBRIDGE_PERGUNTA`, todas as fichas saem em `fichas.csv`: número, área e
    /// estado, e se ele já está no mundo. Em `fichas-lugar.csv`: número, x, y, z, giro, a família
    /// (`aranha`, `regenerador`, `aldeao` ou `-`) e o resto de cada uma.
    #[cfg(debug_assertions)]
    pub fn list(&self, c: Object) {
        if !super::has_beside("fichas.txt") {
            return;
        }
        let Some(file) = std::env::var_os("MODBRIDGE_PERGUNTA") else {
            return;
        };
        let asked = std::path::Path::new(&file).with_file_name("fichas.txt");
        let Some(all) = some((self.all)(c)).filter(|_| asked.exists()) else {
            return;
        };
        _ = std::fs::remove_file(&asked);
        let known = some((self.known)(c, all)).map_or_else(Vec::new, by_number);
        let sheets = self.sheets(c);
        let line = |(code, sheet): &(u32, Object)| {
            let (home, state) = ((self.home)(c, *sheet), (self.status)(c, *sheet));
            let there = known.iter().any(|(n, _)| n == code);
            format!("{code};{home};{state};{there}\n")
        };
        let villager = |s| self.parts.iter().any(|p| p.key == "arma" && p.of.has(s));
        let place = |(code, sheet): &(u32, Object)| {
            let kind = match *sheet {
                s if self.spider.has(s) => "aranha",
                s if self.regenerator.has(s) => "regenerador",
                s if villager(s) => "aldeao",
                _ => "-",
            };
            let Nest { at, yaw, sheet, .. } = self.read(c, *sheet, &sheets)?;
            let [x, y, z] = at;
            Some(format!(
                "{code} {x:.2} {y:.2} {z:.2} {yaw:.1} {kind} {sheet}\n"
            ))
        };
        let places: String = sheets.iter().filter_map(place).collect();
        crate::carry::answer(asked.with_file_name("fichas-lugar.csv"), places);
        let said: String = sheets.iter().map(line).collect();
        crate::carry::answer(asked.with_file_name("fichas.csv"), said);
    }
}

/// Só sai quem está no mundo por inteiro, e que o jogo ainda não tirou.
fn may_leave(status: i32) -> bool {
    let whole = PERMITTED | READY | ACTIVE;
    status & whole == whole && status & OVER == 0
}

fn write(words: &[(&str, u32)]) -> String {
    let all = words.iter().map(|(key, value)| format!("{key}={value:x}"));
    all.collect::<Vec<_>>().join(";")
}

/// O que não se entende fica de fora: pode vir de uma versão mais nova.
fn words(text: &str) -> impl Iterator<Item = (&str, u32)> {
    text.split(';').filter_map(|word| {
        let (key, value) = word.split_once('=')?;
        Some((key, u32::from_str_radix(value, 16).ok()?))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sheet_goes_and_comes_back_the_same() {
        let all = [
            ("papel", 0xdead_beef),
            ("chance", 0.5f32.to_bits()),
            ("de", 7),
        ];
        let text = write(&all);
        assert_eq!(words(&text).collect::<Vec<_>>(), all);
        assert!(text.len() < 64);
        assert_eq!(words("").count(), 0);
        assert_eq!(words("papel=1;novo;parasita=zz;arma=2").count(), 2);
    }

    #[test]
    fn who_was_taken_out_returns_only_when_called_and_when_the_scene_is_on() {
        let mut one = Barred {
            sheet: 10,
            back: false,
        };
        let out = PERMITTED | READY | OVER;
        assert_eq!(one.next(Some((10, out, false))), Next::Wait);
        assert_eq!(one.next(Some((10, 7, false))), Next::Forget, "voltou só");
        one.back = true;
        assert_eq!(one.next(Some((10, out, true))), Next::Wait, "cena parada");
        assert_eq!(one.next(Some((10, out, false))), Next::Admit);
        assert_eq!(
            one.next(Some((11, out, false))),
            Next::Forget,
            "outra ficha"
        );
        assert_eq!(one.next(None), Next::Forget, "a área fechou");
    }

    #[test]
    fn only_who_is_whole_in_the_world_leaves_it() {
        assert!(may_leave(7));
        for not in [0, 1, 3, 5, 6, 8, 15] {
            assert!(!may_leave(not), "{not}");
        }
    }

    #[test]
    fn a_sheet_used_again_is_read_again() {
        let seen = |active| Seen {
            sheet: 10,
            active,
            birth: Nest {
                at: [0.0; 3],
                yaw: 0.0,
                place: String::new(),
                sheet: String::new(),
            },
        };
        let mut one = seen(false);
        assert!(one.holds(10, PERMITTED), "autorizada, por nascer");
        assert!(one.holds(10, PERMITTED | ACTIVE), "nasceu");
        assert!(one.holds(10, PERMITTED | ACTIVE), "continua no mundo");
        assert!(
            !one.holds(10, PERMITTED),
            "saiu do mundo: o próximo é outro"
        );
        assert!(!seen(true).holds(11, PERMITTED | ACTIVE), "outro objeto");
        assert!(!seen(true).holds(10, ACTIVE), "voltou a esperar");
    }

    #[test]
    fn a_value_the_game_does_not_know_is_not_written() {
        let kinds = Fits::One(vec![0, 1, 2]);
        assert!(kinds.has(2) && !kinds.has(9));
        let rate = Fits::Between(0.0, 100.0);
        assert!(rate.has(1.5f32.to_bits()));
        for bad in [-1.0, 1e9, f32::NAN, f32::INFINITY] {
            assert!(!rate.has(bad.to_bits()), "{bad}");
        }
    }
}

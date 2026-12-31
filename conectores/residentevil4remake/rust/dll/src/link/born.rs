//! Um inimigo novo, igual a um que já está na cena.
//!
//! No jogo, quem cria um inimigo é uma ficha (`CharacterSpawnParam`) posta no cenário, no lugar em que ele nasce. Aqui nasce outra ficha,
//! com o que a do primeiro diz dele, e o próprio jogo faz o resto. O que liga a ficha à campanha (avisos de morte, o que ele solta) não
//! é copiado.

use std::cell::Cell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use mb_loader::memory::{Memory, ProcessMemory};
use mb_re_types::db::{Db, Type};
use mb_re_types::engine::Object;
use mb_re_types::object::{Four, Slot, copy_values, function, keep, some};
use mb_re_types::words::Words;

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type GetStatic = extern "system-unwind" fn(Object) -> Object;
type Create = extern "system-unwind" fn(Object, Object, Object) -> Object;
type Hand = extern "system-unwind" fn(Object, Object, Object);
type Add = extern "system-unwind" fn(Object, Object, Object) -> Object;
type Place = extern "system-unwind" fn(Object, Object, *const Four);
type Set = extern "system-unwind" fn(Object, Object, i32);
type Is = extern "system-unwind" fn(Object, Object) -> bool;
type Switch = extern "system-unwind" fn(Object, Object, bool);

const SHEET: &str = "chainsaw.CharacterSpawnParam";
/// Quem está, ou já esteve, numa cena da história.
const ACTOR: &str = "chainsaw.AppTimelineEventActorBase";
const FOE: &str = "chainsaw.EnemySpawnParam";
const SCALE: &str = "chainsaw.EnemySpawnParam.BodyScaleSetting";

/// O que a ficha nova não copia: o que é de cada uma, e o que a liga à campanha.
const OWN: &[&str] = &[
    "<Awaked>k__BackingField",
    "<IsUpdateDisabled>k__BackingField",
    "<IsInvalidateOnUpdateDisabled>k__BackingField",
    "_ContextID",
    "StatusMutex",
    "ReferenceCounted",
    "RequestedReady",
    "CreateHeadRequestID",
    "CreateBodyRequestID",
    "RequestedSpawn",
    "_DamageNotifyFlag",
    "_DeathNotifyFlag",
    "_IsLinkEnemy",
    "_IsFirstForceMove",
    "_ShouldDropItem",
    "_ItemData",
    "_StampData",
    // Guarda o sorteio do tamanho e o número de quem foi sorteado: cada ficha fica com o seu, e só a medida é copiada.
    "_BodyScale",
];

/// Um campo da ficha: onde fica, quantos bytes tem e como se chama.
type Part = (Slot, usize, String);

/// Só para as provas: o campo, o objeto dividido, a classe dele e os primeiros bytes.
#[cfg(debug_assertions)]
type Shared = (String, u64, u64, Vec<u8>);

pub struct Births {
    from: Get,
    body: Get,
    class: Get,
    owner: Get,
    name: Get,
    folder: Get,
    transform: Get,
    create: Create,
    add: Add,
    place: Place,
    turn: Place,
    head: Get,
    part: Create,
    playing: Is,
    stage: Set,
    ready: Switch,
    permit: Switch,
    stop: Switch,
    suspend: Hand,
    number: Get,
    words: Words,
    all: GetStatic,
    fresh: Get,
    code: extern "system-unwind" fn(Object, Object) -> u32,
    spawner: Get,
    set_spawner: Hand,
    id: Slot,
    /// De cada classe de ficha, os campos que se copiam: onde começam e quantos bytes têm.
    fields: HashMap<u64, Vec<Part>>,
    /// O objeto do tamanho na ficha, e a medida dentro dele.
    scale: [Slot; 2],
    /// O que as cópias dividem com o original, como estava quando nasceram.
    #[cfg(debug_assertions)]
    shared: std::cell::RefCell<Vec<Shared>>,
    /// Os registros das classes do jogo, para saber o que é um objeto.
    records: std::ops::Range<u64>,
    /// A ficha que o jogo está preparando, e desde quando.
    preparing: Cell<Option<(usize, Instant)>>,
    /// Quanto do quadro o último pedido usou: até achar a classe, até a ficha existir, e até o fim.
    pub took: Cell<[Duration; 3]>,
}

/// Primeiro o jogo carrega o modelo, e só depois a pessoa surge: tudo no mesmo quadro seria uma travada.
const PREPARES: Duration = Duration::from_millis(1000);

impl Births {
    pub fn find(types: &Db) -> Result<Self, String> {
        let foe = types.find(FOE).ok_or_else(|| format!("não achei {FOE}"))?;
        let up = |t: Type| std::iter::successors(Some(t), |t| types.parent(*t)).take(32);
        let mut fields = HashMap::new();
        for class in (1..types.len() as u32)
            .map(Type)
            .filter(|t| up(*t).any(|t| t == foe))
        {
            let mut all = Vec::new();
            for of in up(class) {
                let name = types.name(of).unwrap_or_default();
                let mine = types.fields(of).into_iter().filter(|f| !f.is_static);
                all.extend(mine.map(|f| (name.clone(), f)));
                if name == SHEET {
                    break;
                }
            }
            all.sort_by_key(|(_, f)| f.offset);
            let mut copied = Vec::new();
            for (i, (name, field)) in all.iter().enumerate() {
                let end = all
                    .get(i + 1)
                    .map_or((field.offset | 7) + 1, |(_, f)| f.offset);
                if !OWN.contains(&field.name.as_str()) {
                    let size = end.saturating_sub(field.offset) as usize;
                    copied.push((
                        Slot::of(types, name, &field.name)?,
                        size,
                        field.name.clone(),
                    ));
                }
            }
            fields.insert(types.record(class), copied);
        }
        const MANAGER: &str = "chainsaw.CharacterManager";
        const OBJECT: &str = "via.GameObject";
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                body: function(
                    types,
                    "chainsaw.CharacterContext",
                    "get_BodyGameObject",
                    &[],
                )?,
                from: function(
                    types,
                    "chainsaw.CharacterContext",
                    "get_CharacterSpawnParam",
                    &[],
                )?,
                class: function(types, "System.Object", "GetType", &[])?,
                owner: function(types, "via.Component", "get_GameObject", &[])?,
                name: function(types, OBJECT, "get_Name", &[])?,
                folder: function(types, OBJECT, "get_Folder", &[])?,
                transform: function(types, OBJECT, "get_Transform", &[])?,
                create: function(types, OBJECT, "create", &["System.String", "via.Folder"])?,
                add: function(types, OBJECT, "createComponent", &["System.Type"])?,
                place: function(types, "via.Transform", "set_Position", &[])?,
                turn: function(types, "via.Transform", "set_Rotation", &[])?,
                head: function(
                    types,
                    "chainsaw.CharacterContext",
                    "get_HeadGameObject",
                    &[],
                )?,
                part: function(types, OBJECT, "getComponent", &["System.Type"])?,
                playing: function(types, ACTOR, "get_IsPlaying", &[])?,
                stage: function(types, SHEET, "set_StageID", &[])?,
                ready: function(types, SHEET, "readySpawn", &[])?,
                permit: function(types, SHEET, "permitSpawn", &[])?,
                stop: function(types, SHEET, "invalidateSpawn", &[])?,
                suspend: function(types, MANAGER, "requestSuspend", &[])?,
                number: function(types, "chainsaw.Context", "get_ID", &[])?,
                words: Words::find(types)?,
                all: function(types, MANAGER, "get_Instance", &[])?,
                fresh: function(types, MANAGER, "generateDynamicContextID", &[])?,
                code: function(types, "chainsaw.ContextID", "get_Code", &[])?,
                spawner: function(types, "chainsaw.CharacterContext", "get_SpawnerID", &[])?,
                set_spawner: function(types, "chainsaw.CharacterContext", "set_SpawnerID", &[])?,
                id: Slot::of(types, SHEET, "_ContextID")?,
                fields,
                scale: [
                    Slot::of(types, FOE, "_BodyScale")?,
                    Slot::of(types, SCALE, "_IsFixedScale")?,
                ],
                #[cfg(debug_assertions)]
                shared: Default::default(),
                records: types.records(),
                preparing: Cell::new(None),
                took: Cell::default(),
            })
        }
    }

    /// Um objeto do jogo: o primeiro endereço dele leva à classe.
    fn record(&self, at: u64) -> Option<u64> {
        let record = ProcessMemory.ptr(ProcessMemory.ptr(at)?)?;
        self.records.contains(&record).then_some(record)
    }

    /// Copia um campo. `None` = o objeto que está nele não pode ter outro dono agora.
    fn copy(&self, (slot, size, _name): &Part, from: Object, to: Object) -> Option<()> {
        let (from, to) = (slot.at(from)?, slot.at(to)?);
        let bytes = ProcessMemory.block(from, *size)?;
        if let Ok(value) = <[u8; 8]>::try_from(&bytes[..])
            && let Some(object) = some(std::ptr::with_exposed_provenance_mut(u64::from_le_bytes(
                value,
            )
                as usize))
            && self.record(object.addr() as u64).is_some()
        {
            // SAFETY: um objeto que a outra ficha guarda, numa etapa do motor.
            unsafe { keep(object) }.then_some(())?;
            #[cfg(debug_assertions)]
            self.share(_name, object.addr() as u64);
        }
        ProcessMemory.write(to, &bytes).then_some(())
    }

    /// Só para as provas: guarda como está um objeto que a cópia divide com o original.
    #[cfg(debug_assertions)]
    fn share(&self, name: &str, at: u64) {
        let mut all = self.shared.borrow_mut();
        if all.len() < 400
            && all.iter().all(|(_, known, ..)| *known != at)
            && let (Some(class), Some(bytes)) = (self.record(at), ProcessMemory.block(at + 16, 32))
        {
            all.push((name.to_string(), at, class, bytes));
        }
    }

    /// Só para as provas: diz qual objeto dividido o jogo mudou, e em que byte.
    #[cfg(debug_assertions)]
    fn watch(&self) {
        self.shared
            .borrow_mut()
            .retain_mut(|(name, at, class, was)| {
                // Outro objeto no lugar dele: a cena acabou.
                let Some(now) = ProcessMemory
                    .block(*at + 16, was.len())
                    .filter(|_| self.record(*at) == Some(*class))
                else {
                    return false;
                };
                if let Some(i) = (0..was.len()).find(|i| was[*i] != now[*i]) {
                    crate::arms::tell(&format!(
                        "ficha dividida: {name} mudou em +{i:#x}: {was:02x?} para {now:02x?}"
                    ));
                    *was = now;
                }
                true
            });
    }

    /// Cria e devolve o número dele. Só aparece alguns quadros depois, e no zero do mapa: quem chama o leva ao lugar.
    pub fn like(
        &self,
        c: Object,
        who: Object,
        at: [f32; 3],
        turn: &Four,
        stage: i32,
    ) -> Option<u32> {
        let from = some((self.from)(c, who))?;
        let fields = self.fields.get(&self.record(from.addr() as u64)?)?;
        let owner = some((self.owner)(c, from))?;
        let names = [(self.name)(c, owner), (self.folder)(c, owner)];
        let (sheet, id) = self.sheet(c, who, names, some((self.class)(c, from))?, at, turn)?;
        for field in fields {
            self.copy(field, from, sheet);
        }
        // O tamanho do original, no objeto que é só da cópia: dois campos vizinhos, se é fixo e a medida.
        let [setting, fixed] = &self.scale;
        copy_values(setting, fixed, 8, from, sheet);
        self.begin(c, sheet, id, stage)
    }

    /// Cria alguém de uma classe de ficha que não está na cena. `near` empresta o lugar dela na cena e guarda o número novo por um
    /// instante. O próprio jogo carrega o modelo, e isso pode levar segundos.
    pub fn of(
        &self,
        c: Object,
        near: Object,
        class: &str,
        at: [f32; 3],
        turn: &Four,
        stage: i32,
    ) -> Option<u32> {
        let begun = Instant::now();
        let owner = some((self.body)(c, near))?;
        let names = [self.words.text(c, "ModBridge")?, (self.folder)(c, owner)];
        let class = self.words.class(c, class)?;
        let named = begun.elapsed();
        let (sheet, id) = self.sheet(c, near, names, class, at, turn)?;
        let code = self.name_it(c, sheet, id, stage)?;
        // Se outra esperava, ela surge já.
        self.show(c);
        let made = begun.elapsed();
        (self.ready)(c, sheet, true);
        self.took.set([named, made, begun.elapsed()]);
        self.preparing
            .set(Some((sheet.expose_provenance(), Instant::now())));
        Some(code)
    }

    /// Procura já a classe, para não gastar esse tempo quando o amigo chega.
    pub fn warm(&self, c: Object, class: &str) {
        _ = self.words.class(c, class);
    }

    /// Um passo: quem já foi preparado surge.
    pub fn step(&self, c: Object) {
        #[cfg(debug_assertions)]
        self.watch();
        let waited = |(_, since): (usize, Instant)| since.elapsed() >= PREPARES;
        if self.preparing.get().is_some_and(waited) {
            self.show(c);
        }
    }

    fn show(&self, c: Object) {
        // Se a cena mudou nesse meio tempo, a ficha foi embora com ela.
        let sheet = self
            .preparing
            .take()
            .map(|(at, _)| std::ptr::with_exposed_provenance_mut(at));
        if let Some(sheet) = sheet.filter(|s: &Object| self.record(s.addr() as u64).is_some()) {
            (self.permit)(c, sheet, true);
        }
    }

    /// Uma ficha nova e o número dela.
    fn sheet(
        &self,
        c: Object,
        who: Object,
        [name, folder]: [Object; 2],
        class: Object,
        at: [f32; 3],
        turn: &Four,
    ) -> Option<(Object, Object)> {
        let id = some((self.fresh)(c, some((self.all)(c))?))?;
        // O número recém-criado ainda não é do jogo: passa a ser quando algo dele o guarda. Por um instante, o outro personagem.
        let before = (self.spawner)(c, who);
        (self.set_spawner)(c, who, id);
        // SAFETY: o jogo acabou de criá-lo, nesta mesma etapa.
        let kept = unsafe { keep(id) };
        (self.set_spawner)(c, who, before);
        if !kept {
            return None;
        }
        let made = some((self.create)(c, name, folder))?;
        let transform = some((self.transform)(c, made))?;
        let [x, y, z] = at;
        (self.place)(c, transform, &Four([x, y, z, 0.0]));
        (self.turn)(c, transform, turn);
        Some((some((self.add)(c, made, class))?, id))
    }

    /// A ficha pronta passa a valer.
    fn begin(&self, c: Object, sheet: Object, id: Object, stage: i32) -> Option<u32> {
        let code = self.name_it(c, sheet, id, stage)?;
        (self.permit)(c, sheet, true);
        Some(code)
    }

    fn name_it(&self, c: Object, sheet: Object, id: Object, stage: i32) -> Option<u32> {
        let place = self.id.at(sheet)?;
        ProcessMemory
            .write(place, &(id.expose_provenance() as u64).to_le_bytes())
            .then_some(())?;
        (self.stage)(c, sheet, stage);
        Some((self.code)(c, id))
    }

    /// Uma cena da história está com ele? Ela ainda vai mexer no corpo, e o jogo cai se ele não existir mais. A peça de ator fica nele
    /// depois que a cena acaba: ter a peça não diz nada.
    pub fn acting(&self, c: Object, who: Object) -> bool {
        let Some(actor) = self.words.class(c, ACTOR) else {
            return true;
        };
        [self.body, self.head]
            .into_iter()
            .filter_map(|of| some(of(c, who)))
            .filter_map(|object| some((self.part)(c, object, actor)))
            .any(|actor| (self.playing)(c, actor))
    }

    /// Tira alguém da cena, como o jogo faz com quem ficou para trás.
    pub fn end(&self, c: Object, who: Object) {
        match some((self.from)(c, who)) {
            Some(sheet) => (self.stop)(c, sheet, true),
            // Depois que ele nasce, o jogo solta a ficha de quem nós criamos.
            None => (self.suspend)(c, (self.all)(c), (self.number)(c, who)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_of_one_foe_alone_is_never_shared_with_its_copy() {
        // O número, os avisos de morte, o que ele solta e o objeto do tamanho.
        for own in ["_ContextID", "_DeathNotifyFlag", "_ItemData", "_BodyScale"] {
            assert!(OWN.contains(&own), "{own}");
        }
    }
}

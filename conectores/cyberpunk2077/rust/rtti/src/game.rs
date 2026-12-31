//! Leitura do jogo: jogador, câmera, vida, arma, espaços de equipamento e NPCs.
//!
//! Caminho: `GEngine` → sessão → instância do jogo → sistemas (pela classe) e registro de entidades. Cada passo confere
//! a tabela virtual ou a classe do objeto; se algo não bate, a parte vira `None` e o resto continua.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

use crate::map::EngineMap;
use crate::memory::{Memory, f32_at, u64_at};
use crate::names::{fnv32, stat_pool, tweak_id};
use crate::rtti::{Array, KIND_CLASS, Rtti};
use crate::space::{Quat, Vec3, distance, position, quaternion};
use crate::version::GameVersion;

/// Classes do motor conferidas antes de ler: (nome, tamanho). Os tamanhos vêm do código que as registra.
pub const KNOWN_CLASSES: &[(&str, u32)] = &[
    ("entEntity", 0x160),
    ("gameObject", 0x240),
    ("gamePuppet", 0x618),
    ("gameItemObject", 0x2D0),
    ("cpPlayerSystem", 0x605C0),
    ("gameCameraSystem", 0x780),
    ("gameStatPoolsSystem", 0x1A8),
    ("gameTransactionSystem", 0x180),
    ("gameScriptableSystemsContainer", 0xA0),
];

/// Classes que só existem depois de o jogo carregar os scripts.
const SCRIPT_CLASSES: &[&str] = &[
    "PlayerPuppet",
    "NPCPuppet",
    "EquipmentSystem",
    "EquipmentSystemPlayerData",
];

/// Mais entidades que isso no registro = leitura errada.
const MAX_ENTITIES: u32 = 100_000;

#[derive(Debug, Clone, PartialEq)]
pub struct Entity {
    pub id: u64,
    pub addr: u64,
    /// Número de instância do objeto; é a chave do inventário.
    pub instance: u64,
    pub class: String,
    pub is_npc: bool,
    pub position: Vec3,
    pub rotation: Quat,
    /// `None` = o jogo não tem a barra de vida ativa para ela.
    pub health: Option<Health>,
    /// Registro do TweakDB (o texto não fica no executável).
    pub record: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Health {
    pub current: f64,
    pub max: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub position: Vec3,
    pub rotation: Quat,
    pub fov: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Weapon {
    /// `TweakDBID` do item.
    pub record: u64,
    pub class: String,
}

/// Espaços de uma área de equipamento ("Weapon", "ArmsCW"...).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Slots {
    pub total: u32,
    pub used: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Player {
    pub entity: Entity,
    pub camera: Option<Camera>,
    pub weapon: Option<Weapon>,
    /// `None` = não consegui ler.
    pub equipment: Option<BTreeMap<String, Slots>>,
}

/// Resultado da conferência inicial.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    Ready,
    /// O jogo ainda está abrindo.
    Waiting(&'static str),
    /// O que foi lido não é o esperado: não ligar.
    Mismatch(String),
}

pub struct Game<M: Memory> {
    pub rtti: Rtti<M>,
    v: &'static GameVersion,
    systems: HashMap<&'static str, u64>,
    health_pool: u32,
    /// Classe → (nome, é NPC).
    kinds: RefCell<HashMap<u64, (String, bool)>>,
    /// Entidade → objeto, da última varredura.
    seen: RefCell<HashMap<u64, Seen>>,
}

#[derive(Clone, Copy)]
struct Seen {
    object: u64,
    counter: u64,
    is_npc: bool,
}

impl<M: Memory> Game<M> {
    pub fn new(rtti: Rtti<M>, v: &'static GameVersion) -> Game<M> {
        Game {
            rtti,
            v,
            systems: HashMap::new(),
            health_pool: 0,
            kinds: RefCell::default(),
            seen: RefCell::default(),
        }
    }

    /// Confere tipos conhecidos antes de qualquer leitura do jogo.
    pub fn check(&mut self) -> Check {
        for (name, size) in KNOWN_CLASSES {
            let Some(addr) = self.rtti.type_by_name(name) else {
                return Check::Waiting("tipos do motor ainda não registrados");
            };
            let Some(class) = self.rtti.class(addr) else {
                return Check::Mismatch(format!("{name}: descritor ilegível"));
            };
            if class.name != *name || class.size != *size {
                return Check::Mismatch(format!(
                    "{name}: esperava tamanho {size:#x}, li '{}' com {:#x}",
                    class.name, class.size
                ));
            }
            self.systems.insert(name, addr);
        }
        let puppet = self.rtti.lineage(self.systems["gamePuppet"]);
        if !["gameObject", "entEntity"]
            .iter()
            .all(|n| puppet.iter().any(|p| p == n))
        {
            return Check::Mismatch(format!("gamePuppet com herança inesperada: {puppet:?}"));
        }
        for name in SCRIPT_CLASSES {
            match self.rtti.type_by_name(name).map(|t| self.rtti.kind(t)) {
                None => return Check::Waiting("scripts do jogo ainda não carregados"),
                Some(Some(KIND_CLASS)) => {}
                Some(other) => return Check::Mismatch(format!("{name}: espécie {other:?}")),
            }
        }
        let pools = self
            .rtti
            .type_by_name("gamedataStatPoolType")
            .and_then(|e| self.rtti.enum_items(e));
        match pools.and_then(|p| p.into_iter().find(|(n, _)| n == "Health")) {
            Some((_, n)) if (0..0x30).contains(&n) => self.health_pool = n as u32,
            other => return Check::Mismatch(format!("barra de vida não encontrada: {other:?}")),
        }
        Check::Ready
    }

    fn mem(&self) -> &M {
        &self.rtti.mem
    }

    /// Instância do jogo. `None` = menu principal ou carregando.
    pub fn instance(&self) -> Option<u64> {
        let engine = self.mem().ptr(self.rtti.global(self.v.engine))?;
        if !self.rtti.has_vtable(engine, self.v.vt_engine) {
            return None;
        }
        let instance = self.mem().ptr(self.mem().ptr(engine + 0x348)? + 0x10)?;
        let restoring = self.mem().u8(instance + 0x128)? != 0;
        (self.rtti.has_vtable(instance, self.v.vt_game_instance) && !restoring).then_some(instance)
    }

    /// Contador de quadros do motor.
    pub fn frame(&self) -> Option<u32> {
        self.mem()
            .u32(self.mem().ptr(self.rtti.global(self.v.engine))? + 0x28)
    }

    /// Sistema do jogo pela classe, como o `GetSystem` do motor.
    fn system(&self, instance: u64, class: &str) -> Option<u64> {
        self.system_of(instance, *self.systems.get(class)?)
    }

    /// O mesmo, pelo endereço da classe.
    pub fn system_of(&self, instance: u64, key: u64) -> Option<u64> {
        let find = |map: u64, key: u64| {
            let map = EngineMap::open(self.mem(), map)?;
            self.mem()
                .ptr(map.find(self.mem(), fnv32(&key.to_le_bytes()), key, |_| true)? + 0x10)
        };
        // Classe abstrata: o segundo mapa diz qual classe a implementa.
        find(instance + 8, key).or_else(|| find(instance + 8, find(instance + 0x48, key)?))
    }

    /// Objeto de uma referência {ponteiro, contador}, se ainda houver quem o segure.
    fn live(&self, object: u64, counter: u64) -> Option<u64> {
        let strong = self.mem().u32(counter)?;
        (crate::memory::is_object_address(object) && (1..1 << 24).contains(&strong))
            .then_some(object)
    }

    fn handle(&self, addr: u64) -> Option<u64> {
        let h: [u8; 16] = self.mem().array(addr)?;
        self.live(u64_at(&h, 0)?, u64_at(&h, 8)?)
    }

    fn kind_of(&self, class: u64) -> Option<(String, bool)> {
        if let Some(k) = self.kinds.borrow().get(&class) {
            return Some(k.clone());
        }
        let line = self.rtti.lineage(class);
        let kind = (
            line.first()?.clone(),
            line.iter().any(|n| n == "gamePuppet"),
        );
        self.kinds.borrow_mut().insert(class, kind.clone());
        Some(kind)
    }

    fn entity(&self, addr: u64) -> Option<Entity> {
        let e: [u8; 0x160] = self.mem().array(addr)?;
        // 3 e 4: a posição já vale.
        if !matches!(e[0x156], 3 | 4) {
            return None;
        }
        let (class, is_npc) = self.kind_of(self.rtti.class_of(addr)?)?;
        let transform: [u8; 0x20] = self.mem().array(u64_at(&e, 0xB0)?.checked_add(0xE0)?)?;
        Some(Entity {
            id: u64_at(&e, 0x48).filter(|id| *id != 0)?,
            addr,
            instance: u64_at(&e, 0x28)?,
            class,
            is_npc,
            position: position(&transform, 0)?,
            rotation: quaternion(&transform, 0x10)?,
            health: None,
            record: if is_npc {
                self.mem().u64(addr + 0x260).unwrap_or(0)
            } else {
                0
            },
        })
    }

    /// Vida em pontos.
    fn health(&self, pools: u64, entity: u64) -> Option<Health> {
        let map = EngineMap::open(self.mem(), pools + 0xA8)?;
        let hash = stat_pool(entity, self.health_pool);
        let node = map.find(self.mem(), hash, entity, |n| {
            self.mem().u32(n + 0x18) == Some(self.health_pool)
        })?;
        let v: [u8; 12] = self.mem().array(node + 0x1B8)?;
        let (max, percent) = (f64::from(f32_at(&v, 0)?), f64::from(f32_at(&v, 8)?));
        let sane =
            max.is_finite() && (0.0..=1e9).contains(&max) && (0.0..=100.01).contains(&percent);
        sane.then_some(Health {
            current: max * percent / 100.0,
            max,
        })
    }

    /// O jogador deste PC. Os espaços de equipamento custam mais e mudam pouco: só com `with_equipment`.
    pub fn player(&self, with_equipment: bool) -> Option<Player> {
        let instance = self.instance()?;
        let system = self.system(instance, "cpPlayerSystem")?;
        if !self.rtti.has_vtable(system, self.v.vt_player_system) {
            return None;
        }
        let mut entity = self.entity(self.handle(system + 0x60580)?)?;
        entity.is_npc = false;
        entity.health = self.pools(instance).and_then(|p| self.health(p, entity.id));
        Some(Player {
            camera: self.camera(instance),
            weapon: self.weapon(instance, &entity),
            equipment: with_equipment
                .then(|| self.equipment(instance, entity.id))
                .flatten(),
            entity,
        })
    }

    fn pools(&self, instance: u64) -> Option<u64> {
        self.system(instance, "gameStatPoolsSystem")
            .filter(|s| self.rtti.has_vtable(*s, self.v.vt_stat_pools))
    }

    /// Endereço do sistema de câmeras, com um save carregado.
    pub fn camera_system(&self) -> Option<u64> {
        self.camera_at(self.instance()?)
    }

    fn camera_at(&self, instance: u64) -> Option<u64> {
        self.system(instance, "gameCameraSystem")
            .filter(|s| self.rtti.has_vtable(*s, self.v.vt_camera_system))
    }

    fn camera(&self, instance: u64) -> Option<Camera> {
        let system = self.camera_at(instance)?;
        let d: [u8; 0x24] = self.mem().array(system + 0x500)?;
        let fov = f32_at(&d, 0x20).filter(|f| (1.0..179.0).contains(f))?;
        Some(Camera {
            position: position(&d, 0)?,
            rotation: quaternion(&d, 0x10)?,
            fov,
        })
    }

    /// Item na mão direita.
    fn weapon(&self, instance: u64, owner: &Entity) -> Option<Weapon> {
        let system = self.system(instance, "gameTransactionSystem")?;
        if !self.rtti.has_vtable(system, self.v.vt_transactions) {
            return None;
        }
        let map = EngineMap::open(self.mem(), system + 0x80)?;
        let node = map.find(self.mem(), owner.instance as u32, owner.instance, |_| true)?;
        let holder = self.handle(node + 0x10)?;
        let slot = tweak_id("AttachmentSlots.WeaponRight");
        let found = Array::read(self.mem(), holder + 0xB0, 256)?
            .items(0x90)
            .find(|s| self.mem().u64(*s).map(|id| id & 0xFF_FFFF_FFFF) == Some(slot))?;
        let item = self.handle(found + 8)?;
        let line = self.rtti.lineage(self.rtti.class_of(item)?);
        if !line.iter().any(|n| n == "gameItemObject") {
            return None;
        }
        let record = self.mem().u64(item + 0x288)? & 0xFF_FFFF_FFFF;
        (record != 0).then(|| Weapon {
            record,
            class: line[0].clone(),
        })
    }

    /// Espaços de equipamento do jogador: vem do `EquipmentSystem` dos scripts do próprio jogo.
    fn equipment(&self, instance: u64, owner: u64) -> Option<BTreeMap<String, Slots>> {
        let mem = self.mem();
        let container = self.system(instance, "gameScriptableSystemsContainer")?;
        let system = Array::read(mem, container + 0x58, 4096)?
            .items(16)
            .filter_map(|h| self.handle(h))
            .find(|o| self.class_name(*o).as_deref() == Some("EquipmentSystem"))?;
        let owners = self.field(system, "m_ownerData")?;
        let data = Array::read(mem, owners, 64)?
            .items(16)
            .filter_map(|h| self.handle(h))
            .find(|o| self.field(*o, "m_ownerID").and_then(|a| mem.u64(a)) == Some(owner))?;

        let loadout = self
            .rtti
            .property(self.rtti.class_of(data)?, "m_equipment")?;
        let areas = self.rtti.property(loadout.type_addr, "equipAreas")?;
        let area_class = self.class_any(&["gameSEquipArea", "SEquipArea"])?;
        let slot_class = self.class_any(&["gameSEquipSlot", "SEquipSlot"])?;
        let area_type = self.rtti.property(area_class.addr, "areaType")?;
        let slots = self.rtti.property(area_class.addr, "equipSlots")?;
        let item = self.rtti.property(slot_class.addr, "itemID")?;
        let names: HashMap<i64, String> = self
            .rtti
            .enum_items(area_type.type_addr)?
            .into_iter()
            .map(|(n, v)| (v, n))
            .collect();
        let size = usize::from(self.rtti.enum_size(area_type.type_addr)?);

        let list = loadout.address(mem, data)? + u64::from(areas.offset);
        let mut out = BTreeMap::new();
        for area in Array::read(mem, list, 256)?.items(area_class.size) {
            let mut raw = [0u8; 8];
            raw[..size].copy_from_slice(&mem.block(area + u64::from(area_type.offset), size)?);
            let name = names.get(&i64::from_le_bytes(raw))?.clone();
            let items = Array::read(mem, area + u64::from(slots.offset), 256)?;
            let used = items
                .items(slot_class.size)
                .filter(|s| {
                    mem.u64(s + u64::from(item.offset))
                        .is_some_and(|id| id & 0xFF_FFFF_FFFF != 0)
                })
                .count() as u32;
            out.insert(
                name,
                Slots {
                    total: items.count,
                    used,
                },
            );
        }
        Some(out)
    }

    fn class_any(&self, names: &[&str]) -> Option<std::rc::Rc<crate::rtti::Class>> {
        names
            .iter()
            .find_map(|n| self.rtti.class(self.rtti.type_by_name(n)?))
            .filter(|c| c.size > 0)
    }

    fn class_name(&self, object: u64) -> Option<String> {
        Some(self.rtti.class(self.rtti.class_of(object)?)?.name.clone())
    }

    fn field(&self, object: u64, name: &str) -> Option<u64> {
        self.rtti
            .property(self.rtti.class_of(object)?, name)?
            .address(self.mem(), object)
    }

    /// Atualiza a lista de NPCs do registro de entidades. O registro tem milhares de objetos do cenário; a classe de
    /// cada um só é lida na primeira vez, e entre uma varredura e outra só os NPCs são relidos.
    pub fn scan(&self) -> Option<usize> {
        let registry = self
            .mem()
            .ptr(self.mem().ptr(self.instance()? + 0x78)? + 0xD0)?;
        if !self.rtti.has_vtable(registry, self.v.vt_entity_registry) {
            return None;
        }
        let map =
            EngineMap::open(self.mem(), registry + 0x50).filter(|m| m.count <= MAX_ENTITIES)?;
        let mut seen = HashMap::new();
        for n in map.nodes(self.mem())? {
            let (Some(id), Some(object), Some(counter)) =
                (u64_at(&n, 8), u64_at(&n, 0x10), u64_at(&n, 0x18))
            else {
                continue;
            };
            let known = self
                .seen
                .borrow()
                .get(&id)
                .copied()
                .filter(|s| s.object == object);
            let is_npc = match known {
                Some(s) => s.is_npc,
                None => {
                    let kind = self
                        .live(object, counter)
                        .and_then(|o| self.kind_of(self.rtti.class_of(o)?));
                    match kind {
                        Some(k) => k.1,
                        None => continue, // ainda sendo criado: tenta de novo na próxima
                    }
                }
            };
            seen.insert(
                id,
                Seen {
                    object,
                    counter,
                    is_npc,
                },
            );
        }
        let npcs = seen.values().filter(|s| s.is_npc).count();
        *self.seen.borrow_mut() = seen;
        Some(npcs)
    }

    /// NPCs da última varredura a até `radius` metros de `center`, do mais perto ao mais longe, no máximo `limit`.
    pub fn npcs(&self, center: Vec3, except: u64, radius: f64, limit: usize) -> Vec<Entity> {
        let seen = self.seen.borrow();
        let mut out: Vec<(f64, Entity)> = seen
            .iter()
            .filter(|(id, s)| s.is_npc && **id != except)
            .filter_map(|(id, s)| {
                let e = self
                    .entity(self.live(s.object, s.counter)?)
                    .filter(|e| e.id == *id)?;
                let d = distance(e.position, center);
                (d <= radius).then_some((d, e))
            })
            .collect();
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.truncate(limit);
        let pools = self.instance().and_then(|i| self.pools(i));
        out.into_iter()
            .map(|(_, mut e)| {
                e.health = pools.and_then(|p| self.health(p, e.id));
                e
            })
            .collect()
    }

    /// Texto curto para o log quando o jogador não pôde ser lido: diz em que passo parou.
    pub fn diagnose(&self) -> String {
        let engine = self.mem().ptr(self.rtti.global(self.v.engine));
        let Some(e) = engine.filter(|e| self.rtti.has_vtable(*e, self.v.vt_engine)) else {
            return "motor não reconhecido".into();
        };
        let Some(i) = self
            .mem()
            .ptr(e + 0x348)
            .and_then(|s| self.mem().ptr(s + 0x10))
        else {
            return "sem instância do jogo (menu principal?)".into();
        };
        if !self.rtti.has_vtable(i, self.v.vt_game_instance) {
            return "instância do jogo não reconhecida".into();
        }
        let missing: Vec<&str> = KNOWN_CLASSES[4..]
            .iter()
            .map(|c| c.0)
            .filter(|c| self.system(i, c).is_none())
            .collect();
        if !missing.is_empty() {
            return format!("sistemas não encontrados: {}", missing.join(", "));
        }
        "sistemas encontrados, mas sem jogador pronto (carregando?)".into()
    }
}

/// `TweakDBID` como o contrato o leva: hexadecimal de 40 bits (CRC32 e tamanho).
pub fn record_text(id: u64) -> String {
    format!("0x{:010x}", id & 0xFF_FFFF_FFFF)
}

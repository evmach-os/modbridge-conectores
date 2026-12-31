//! Sistema de tipos da REDengine 4: tipos, propriedades e enumerações pelo nome, sem chamar código do jogo.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::map::EngineMap;
use crate::memory::{Memory, is_object_address, u32_at, u64_at};
use crate::names::{cname, fold};
use crate::version::GameVersion;

/// Espécie de um tipo (a ordem do motor).
pub const KINDS: [&str; 17] = [
    "Name",
    "Fundamental",
    "Class",
    "Array",
    "Simple",
    "Enum",
    "StaticArray",
    "NativeArray",
    "Pointer",
    "Handle",
    "WeakHandle",
    "ResourceReference",
    "ResourceAsyncReference",
    "BitField",
    "LegacySingleChannelCurve",
    "ScriptReference",
    "FixedArray",
];
pub const KIND_CLASS: u8 = 2;
pub const KIND_ENUM: u8 = 5;
pub const KIND_BITFIELD: u8 = 13;

const MAX_PARENTS: usize = 32;
/// Bit das propriedades guardadas no bloco de valores de script do objeto.
const SCRIPT_VALUE: u64 = 1 << 21;

/// Classe já lida (o descritor de um tipo não muda depois de registrado).
#[derive(Debug, Clone)]
pub struct Class {
    pub addr: u64,
    pub name: String,
    pub size: u32,
    pub flags: u32,
    pub parent: u64,
    /// Só as propriedades da própria classe.
    pub properties: Vec<Property>,
}

impl Class {
    pub fn is_abstract(&self) -> bool {
        self.flags & 1 != 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Property {
    pub name: u64,
    pub type_addr: u64,
    pub offset: u32,
    pub flags: u64,
}

impl Property {
    /// Endereço do valor num objeto (`IScriptable`): direto ou no bloco de valores de script.
    pub fn address<M: Memory>(&self, mem: &M, object: u64) -> Option<u64> {
        let base = if self.flags & SCRIPT_VALUE != 0 {
            mem.ptr(object + 0x38)?
        } else {
            object
        };
        base.checked_add(u64::from(self.offset))
    }
}

/// Vetor dinâmico do motor: dados, capacidade, quantidade.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Array {
    pub data: u64,
    pub count: u32,
}

impl Array {
    pub fn read<M: Memory>(mem: &M, addr: u64, max: u32) -> Option<Array> {
        let h: [u8; 16] = mem.array(addr)?;
        let (data, capacity, count) = (u64_at(&h, 0)?, u32_at(&h, 8)?, u32_at(&h, 12)?);
        if count == 0 {
            return Some(Array { data: 0, count: 0 });
        }
        (count <= capacity && count <= max && is_object_address(data))
            .then_some(Array { data, count })
    }

    /// Endereço de cada elemento.
    pub fn items(self, stride: u32) -> impl Iterator<Item = u64> {
        (0..u64::from(self.count)).map(move |i| self.data + i * u64::from(stride))
    }
}

/// Acesso ao sistema de tipos.
pub struct Rtti<M: Memory> {
    pub mem: M,
    base: u64,
    system: u64,
    name_pool: u64,
    names: RefCell<HashMap<u64, String>>,
    classes: RefCell<HashMap<u64, Option<std::rc::Rc<Class>>>>,
}

impl<M: Memory> Rtti<M> {
    /// Liga ao sistema de tipos. `Ok(None)` = o jogo ainda não o iniciou.
    pub fn open(mem: M, base: u64, v: &GameVersion) -> Result<Option<Rtti<M>>, String> {
        let at = |rva: u32| base + u64::from(rva);
        let ready = mem
            .u8(at(v.type_system_ready))
            .ok_or("não consegui ler a memória do jogo")?;
        if ready == 0 {
            return Ok(None);
        }
        let system = at(v.type_system);
        match mem.u64(system) {
            Some(0) => return Ok(None),
            Some(vt) if vt == at(v.type_system_vtable) => {}
            other => {
                return Err(format!(
                    "sistema de tipos não reconhecido (tabela {other:x?})"
                ));
            }
        }
        Ok(Some(Rtti {
            mem,
            base,
            system,
            name_pool: at(v.name_pool),
            names: RefCell::default(),
            classes: RefCell::default(),
        }))
    }

    /// Texto de um `CName`.
    pub fn name(&self, hash: u64) -> Option<String> {
        if hash == 0 {
            return Some(String::new());
        }
        if let Some(n) = self.names.borrow().get(&hash) {
            return Some(n.clone());
        }
        // Os nós têm tamanho variável e não são alinhados a 8, ao contrário dos objetos do motor.
        let mut node = self
            .mem
            .u64(self.name_pool + 0x18 + (hash & 0x7_FFFF) * 8)?;
        for _ in 0..1024 {
            let h: [u8; 0x14] = self.mem.array(node)?;
            if u64_at(&h, 0)? == hash {
                let text = self.mem.block(node + 0x14, usize::from(h[0x10]))?;
                let text = String::from_utf8_lossy(&text)
                    .trim_end_matches('\0')
                    .to_string();
                self.names.borrow_mut().insert(hash, text.clone());
                return Some(text);
            }
            node = u64_at(&h, 8)?;
        }
        None
    }

    fn types(&self) -> Option<EngineMap> {
        EngineMap::open(&self.mem, self.system + 0x10)
    }

    pub fn type_count(&self) -> u32 {
        self.types().map_or(0, |m| m.count)
    }

    /// Descritor de um tipo pelo nome.
    pub fn type_by_name(&self, name: &str) -> Option<u64> {
        let key = cname(name);
        let node = self.types()?.find(&self.mem, fold(key), key, |_| true)?;
        self.mem.ptr(node + 0x10)
    }

    /// Todos os tipos registrados: (nome, endereço).
    pub fn all_types(&self) -> Option<Vec<(u64, u64)>> {
        let nodes = self.types()?.nodes(&self.mem)?;
        Some(
            nodes
                .iter()
                .filter_map(|n| Some((u64_at(n, 8)?, u64_at(n, 0x10)?)))
                .collect(),
        )
    }

    /// Espécie do tipo. No motor é uma função virtual que só devolve uma constante; o número é lido dos bytes dela.
    pub fn kind(&self, type_addr: u64) -> Option<u8> {
        let function = self.mem.u64(self.mem.ptr(type_addr)? + 0x20)?;
        match self.mem.array::<3>(function)? {
            [0xB0, kind, 0xC3] => Some(kind),
            [0x32 | 0x33, 0xC0, 0xC3] => Some(0),
            _ => None,
        }
        .filter(|k| usize::from(*k) < KINDS.len())
    }

    pub fn class_by_name(&self, name: &str) -> Option<std::rc::Rc<Class>> {
        self.class(self.type_by_name(name)?)
            .filter(|c| c.name == name)
    }

    /// Lê o descritor de uma classe.
    pub fn class(&self, addr: u64) -> Option<std::rc::Rc<Class>> {
        if let Some(c) = self.classes.borrow().get(&addr) {
            return c.clone();
        }
        let class = self.read_class(addr).map(std::rc::Rc::new);
        if class.is_some() {
            self.classes.borrow_mut().insert(addr, class.clone());
        }
        class
    }

    fn read_class(&self, addr: u64) -> Option<Class> {
        if !is_object_address(addr) || self.kind(addr)? != KIND_CLASS {
            return None;
        }
        let d: [u8; 0x78] = self.mem.array(addr)?;
        let list = Array::read(&self.mem, addr + 0x28, 8192)?;
        let mut properties = Vec::with_capacity(list.count as usize);
        for slot in list.items(8) {
            let p: [u8; 0x30] = self.mem.array(self.mem.ptr(slot)?)?;
            properties.push(Property {
                type_addr: u64_at(&p, 0)?,
                name: u64_at(&p, 8)?,
                offset: u32_at(&p, 0x20)?,
                flags: u64_at(&p, 0x28)?,
            });
        }
        Some(Class {
            addr,
            name: self.name(u64_at(&d, 0x18)?)?,
            size: u32_at(&d, 0x68)?,
            flags: u32_at(&d, 0x70)?,
            parent: u64_at(&d, 0x10)?,
            properties,
        })
    }

    /// Propriedade pelo nome, procurando também nas classes de cima. Nomes de script podem vir com ou sem `m_`.
    pub fn property(&self, class: u64, name: &str) -> Option<Property> {
        let bare = name.strip_prefix("m_").unwrap_or(name);
        let wanted = [cname(bare), cname(&format!("m_{bare}"))];
        let mut at = class;
        for _ in 0..MAX_PARENTS {
            let c = self.class(at)?;
            if let Some(p) = c.properties.iter().find(|p| wanted.contains(&p.name)) {
                return Some(*p);
            }
            at = c.parent;
        }
        None
    }

    /// Nomes da classe e de todas acima dela, da mais específica à mais geral.
    pub fn lineage(&self, class: u64) -> Vec<String> {
        let mut out = Vec::new();
        let mut at = class;
        while let Some(c) = (out.len() < MAX_PARENTS).then(|| self.class(at)).flatten() {
            out.push(c.name.clone());
            at = c.parent;
        }
        out
    }

    /// Classe de um objeto `IScriptable`: a dinâmica (scripts) ou, sem ela, a nativa.
    pub fn class_of(&self, object: u64) -> Option<u64> {
        if let Some(class) = self.mem.ptr(object + 0x30) {
            return Some(class);
        }
        // GetNativeType: `mov rax,[rip+d]; ret`. Lê o global direto, sem chamar a função.
        let function = self.mem.u64(self.mem.ptr(object)?)?;
        let code: [u8; 8] = self.mem.array(function)?;
        if code[..3] != [0x48, 0x8B, 0x05] || code[7] != 0xC3 {
            return None;
        }
        let disp = i32::from_le_bytes([code[3], code[4], code[5], code[6]]);
        self.mem
            .ptr((function + 7).checked_add_signed(i64::from(disp))?)
    }

    /// Itens de uma enumeração: (nome, valor).
    pub fn enum_items(&self, addr: u64) -> Option<Vec<(String, i64)>> {
        if self.kind(addr)? != KIND_ENUM {
            return None;
        }
        let names = Array::read(&self.mem, addr + 0x28, 65536)?;
        let values = Array::read(&self.mem, addr + 0x38, 65536)?;
        if names.count != values.count {
            return None;
        }
        names
            .items(8)
            .zip(values.items(8))
            .map(|(n, v)| Some((self.name(self.mem.u64(n)?)?, self.mem.u64(v)? as i64)))
            .collect()
    }

    /// Bytes que um valor da enumeração ocupa.
    pub fn enum_size(&self, addr: u64) -> Option<u8> {
        self.mem
            .u8(addr + 0x20)
            .filter(|s| matches!(s, 1 | 2 | 4 | 8))
    }

    /// Confere se `object` tem a tabela virtual `rva`.
    pub fn has_vtable(&self, object: u64, rva: u32) -> bool {
        self.mem.u64(object) == Some(self.base + u64::from(rva))
    }

    pub fn global(&self, rva: u32) -> u64 {
        self.base + u64::from(rva)
    }
}

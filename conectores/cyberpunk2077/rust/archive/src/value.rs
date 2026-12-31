//! O conteúdo de um objeto: propriedades com nome e tipo. O que este leitor não conhece fica em bytes e volta igual.

use anyhow::{Context, Result, bail, ensure};

use crate::cr2w::Cr2w;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// Número, `Bool`, `CRUID`, referência ou enumeração, com a largura do tipo.
    Plain(Vec<u8>),
    List(Vec<Value>),
    Class(Class),
    /// Um tipo que não sabemos abrir.
    Raw(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Property {
    pub name: String,
    pub kind: String,
    pub value: Value,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Class {
    pub fields: Vec<Property>,
}

/// Largura dos tipos simples.
fn width(kind: &str) -> Option<usize> {
    Some(match kind {
        "Bool" | "Uint8" | "Int8" => 1,
        "Uint16" | "Int16" | "CName" => 2,
        "Uint32" | "Int32" | "Float" => 4,
        "Uint64" | "Int64" | "Double" | "CRUID" | "TweakDBID" => 8,
        "DataBuffer" | "serializationDeferredDataBuffer" | "SharedDataBuffer" => 4,
        _ if kind.starts_with("handle:") || kind.starts_with("whandle:") => 4,
        _ if kind.starts_with("raRef:") || kind.starts_with("rRef:") => 2,
        _ => return None,
    })
}

/// `array:T`, `static:N,T`, `[N]T`: o tipo de dentro.
fn inner(kind: &str) -> Option<&str> {
    if let Some(t) = kind.strip_prefix("array:") {
        return Some(t);
    }
    let rest = kind.strip_prefix("static:")?;
    rest.split_once(',').map(|(_, t)| t)
}

struct Reader<'a> {
    file: &'a Cr2w,
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        ensure!(self.bytes.len() >= n, "valor cortado");
        let (part, rest) = self.bytes.split_at(n);
        self.bytes = rest;
        Ok(part)
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into()?))
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?))
    }

    fn class(&mut self) -> Result<Class> {
        ensure!(self.take(1)? == [0], "não é um objeto");
        let mut fields = Vec::new();
        loop {
            let name = self.u16()?;
            if name == 0 {
                return Ok(Class { fields });
            }
            let kind = self.u16()?;
            let known = self.file.names.len();
            ensure!(usize::from(name.max(kind)) < known, "nome fora da tabela");
            let size = self
                .u32()?
                .checked_sub(4)
                .context("tamanho pequeno demais")?;
            let bytes = self.take(size as usize)?;
            let kind = self.file.name_of(kind).to_string();
            fields.push(Property {
                name: self.file.name_of(name).to_string(),
                value: whole(self.file, &kind, bytes),
                kind,
            });
        }
    }

    fn value(&mut self, kind: &str) -> Result<Value> {
        if let Some(n) = width(kind) {
            return Ok(Value::Plain(self.take(n)?.to_vec()));
        }
        let Some(kind) = inner(kind) else {
            return self.class().map(Value::Class);
        };
        let count = self.u32()? as usize;
        ensure!(count <= self.bytes.len(), "lista absurda");
        // Uma enumeração é o número de um nome; só a conta do tamanho a distingue de uma classe.
        if width(kind).is_none() && inner(kind).is_none() && self.bytes.len() == count * 2 {
            let all = (0..count).map(|_| Ok(Value::Plain(self.take(2)?.to_vec())));
            return Ok(Value::List(all.collect::<Result<_>>()?));
        }
        let all = (0..count).map(|_| self.value(kind));
        Ok(Value::List(all.collect::<Result<_>>()?))
    }
}

/// O valor inteiro de uma propriedade. Se a volta não sair igual, fica em bytes.
fn whole(file: &Cr2w, kind: &str, bytes: &[u8]) -> Value {
    if width(kind).is_none() && inner(kind).is_none() && bytes.len() == 2 {
        return Value::Plain(bytes.to_vec());
    }
    let mut r = Reader { file, bytes };
    match r.value(kind) {
        Ok(v) if r.bytes.is_empty() => v,
        _ => Value::Raw(bytes.to_vec()),
    }
}

/// Lê um objeto do recurso.
pub fn read(file: &Cr2w, object: usize) -> Result<Class> {
    let object = file.objects.get(object).context("objeto não existe")?;
    let mut r = Reader {
        file,
        bytes: &object.data,
    };
    let class = r.class()?;
    ensure!(
        r.bytes.is_empty(),
        "sobraram {} bytes no objeto",
        r.bytes.len()
    );
    Ok(class)
}

/// Escreve um objeto de volta; nomes novos entram na tabela do recurso.
pub fn write(file: &mut Cr2w, object: usize, class: &Class) -> Result<()> {
    let mut out = Vec::new();
    put_class(file, class, &mut out)?;
    file.objects
        .get_mut(object)
        .context("objeto não existe")?
        .data = out;
    Ok(())
}

pub(crate) fn put_class(file: &mut Cr2w, class: &Class, out: &mut Vec<u8>) -> Result<()> {
    out.push(0);
    for p in &class.fields {
        out.extend(file.name(&p.name)?.to_le_bytes());
        out.extend(file.name(&p.kind)?.to_le_bytes());
        let at = out.len();
        out.extend([0; 4]);
        put(file, &p.value, out)?;
        let size = u32::try_from(out.len() - at)?;
        out[at..at + 4].copy_from_slice(&size.to_le_bytes());
    }
    out.extend([0, 0]);
    Ok(())
}

fn put(file: &mut Cr2w, value: &Value, out: &mut Vec<u8>) -> Result<()> {
    match value {
        Value::Plain(b) | Value::Raw(b) => out.extend(b),
        Value::Class(c) => put_class(file, c, out)?,
        Value::List(all) => {
            out.extend(u32::try_from(all.len())?.to_le_bytes());
            all.iter().try_for_each(|v| put(file, v, out))?;
        }
    }
    Ok(())
}

impl From<u8> for Value {
    fn from(v: u8) -> Self {
        Value::Plain(vec![v])
    }
}
impl From<u16> for Value {
    fn from(v: u16) -> Self {
        Value::Plain(v.to_le_bytes().to_vec())
    }
}
impl From<u32> for Value {
    fn from(v: u32) -> Self {
        Value::Plain(v.to_le_bytes().to_vec())
    }
}
impl From<u64> for Value {
    fn from(v: u64) -> Self {
        Value::Plain(v.to_le_bytes().to_vec())
    }
}
impl From<f32> for Value {
    fn from(v: f32) -> Self {
        Value::Plain(v.to_le_bytes().to_vec())
    }
}

impl Value {
    pub fn number(&self) -> Option<u64> {
        let Value::Plain(b) = self else { return None };
        let mut all = [0; 8];
        all.get_mut(..b.len())?.copy_from_slice(b);
        Some(u64::from_le_bytes(all))
    }
    pub fn float(&self) -> Option<f32> {
        let Value::Plain(b) = self else { return None };
        Some(f32::from_le_bytes(b.as_slice().try_into().ok()?))
    }
    pub fn list(&self) -> Option<&[Value]> {
        if let Value::List(all) = self {
            Some(all)
        } else {
            None
        }
    }
    pub fn class(&self) -> Option<&Class> {
        if let Value::Class(c) = self {
            Some(c)
        } else {
            None
        }
    }
}

impl Class {
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.fields
            .iter()
            .find(|p| p.name == name)
            .map(|p| &p.value)
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut Value> {
        self.fields
            .iter_mut()
            .find(|p| p.name == name)
            .map(|p| &mut p.value)
    }

    /// Um campo dentro de outros: `header.renderChunkInfos`.
    pub fn at(&self, path: &str) -> Option<&Value> {
        match path.split_once('.') {
            None => self.get(path),
            Some((first, rest)) => self.get(first)?.class()?.at(rest),
        }
    }

    /// Troca um campo; se ele estava no valor padrão (ausente), entra no fim, com o tipo dado.
    pub fn set(&mut self, name: &str, kind: &str, value: impl Into<Value>) {
        let value = value.into();
        match self.get_mut(name) {
            Some(old) => *old = value,
            None => self.fields.push(Property {
                name: name.into(),
                kind: kind.into(),
                value,
            }),
        }
    }

    pub fn class_mut(&mut self, name: &str) -> Result<&mut Class> {
        match self.get_mut(name) {
            Some(Value::Class(c)) => Ok(c),
            _ => bail!("sem o campo {name}"),
        }
    }
}

/// Os bytes que não soubemos abrir, em todos os níveis (para conferir a cobertura).
pub fn unknown(class: &Class) -> Vec<&str> {
    fn walk<'a>(v: &'a Value, kind: &'a str, out: &mut Vec<&'a str>) {
        match v {
            Value::Raw(_) => out.push(kind),
            Value::List(all) => all.iter().for_each(|v| walk(v, kind, out)),
            Value::Class(c) => c.fields.iter().for_each(|p| walk(&p.value, &p.kind, out)),
            Value::Plain(_) => {}
        }
    }
    let mut out = Vec::new();
    class
        .fields
        .iter()
        .for_each(|p| walk(&p.value, &p.kind, &mut out));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cr2w::Object;

    #[test]
    fn ida_e_volta_com_listas_e_classes() {
        let mut file = Cr2w {
            version: 195,
            flags: 0,
            time: 0,
            build: 0,
            names: vec![String::new()],
            imports: vec![],
            properties: vec![],
            buffers: vec![],
            embedded: vec![],
            objects: vec![Object {
                class: 0,
                flags: 0,
                parent: 0,
                template: 0,
                data: vec![0, 0, 0],
            }],
        };
        assert_eq!(read(&file, 0).unwrap(), Class::default());
        let mut point = Class::default();
        point.set("X", "Float", 1.5f32);
        let mut c = Class::default();
        c.set("n", "Uint16", 7u16);
        c.set(
            "pontos",
            "array:Vector3",
            Value::List(vec![Value::Class(point.clone()), Value::Class(point)]),
        );
        c.set(
            "dentro",
            "array:array:Uint8",
            Value::List(vec![Value::List(vec![3u8.into()]), Value::List(vec![])]),
        );
        c.set("estranho", "Coisa", Value::Raw(vec![9, 9, 9]));
        write(&mut file, 0, &c).unwrap();
        let back = read(&file, 0).unwrap();
        assert_eq!(back, c);
        assert_eq!(unknown(&back), ["Coisa"]);
        assert_eq!(back.get("n").and_then(Value::number), Some(7));
        c.set("n", "Uint16", 8u16);
        assert_eq!(
            (c.fields.len(), c.at("n").and_then(Value::number)),
            (4, Some(8))
        );
    }
}

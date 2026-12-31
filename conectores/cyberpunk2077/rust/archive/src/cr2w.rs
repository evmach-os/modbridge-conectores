//! O recurso (`CR2W`): dez tabelas e, depois, os objetos. Aqui as tabelas viram listas, e a escrita refaz os endereços e as
//! contas. O conteúdo de cada objeto fica em bytes: quem o muda usa [`crate::value`].

use anyhow::{Context, Result, ensure};

use crate::hash::fnv1a;

const HEADER: usize = 40;
const TABLES: usize = 10;
const START: usize = HEADER + TABLES * 12;
/// O valor no lugar da conferência enquanto ela é calculada.
const UNSUMMED: u32 = 0xDEAD_BEEF;

/// Um recurso que este usa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Import {
    pub path: String,
    pub class: u16,
    pub flags: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Object {
    pub class: u16,
    pub flags: u16,
    /// 0 = nenhum; senão, o número do objeto + 1.
    pub parent: u32,
    pub template: u32,
    pub data: Vec<u8>,
}

/// Um buffer. Os bytes dele ficam em outro trecho do pacote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Buffer {
    pub flags: u32,
    pub index: u32,
    pub stored: u32,
    pub size: u32,
    pub crc: u32,
}

/// Um recurso guardado dentro deste.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Embedded {
    pub import: u32,
    pub object: u32,
    pub hash: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cr2w {
    pub version: u32,
    pub flags: u32,
    pub time: u64,
    pub build: u32,
    /// O primeiro é sempre vazio.
    pub names: Vec<String>,
    pub imports: Vec<Import>,
    pub properties: Vec<[u8; 16]>,
    pub objects: Vec<Object>,
    pub buffers: Vec<Buffer>,
    pub embedded: Vec<Embedded>,
}

pub fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(u32::MAX, |c, b| {
        (0..8).fold(c ^ u32::from(*b), |c, _| {
            if c & 1 == 1 {
                (c >> 1) ^ 0xEDB8_8320
            } else {
                c >> 1
            }
        })
    })
}

/// O número de um nome: as duas metades do FNV-1a, uma sobre a outra.
fn name_hash(text: &str) -> u32 {
    let h = fnv1a(text.as_bytes());
    (h >> 32) as u32 ^ h as u32
}

struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn part(&self, at: usize, len: usize) -> Result<&[u8]> {
        let end = at.checked_add(len).context("endereço absurdo")?;
        self.0.get(at..end).context("recurso cortado")
    }
    fn u16(&self, at: usize) -> Result<u16> {
        Ok(u16::from_le_bytes(self.part(at, 2)?.try_into()?))
    }
    fn u32(&self, at: usize) -> Result<u32> {
        Ok(u32::from_le_bytes(self.part(at, 4)?.try_into()?))
    }
    fn u64(&self, at: usize) -> Result<u64> {
        Ok(u64::from_le_bytes(self.part(at, 8)?.try_into()?))
    }
}

impl Cr2w {
    pub fn read(bytes: &[u8]) -> Result<Self> {
        let b = Bytes(bytes);
        ensure!(bytes.starts_with(b"CR2W"), "não é um recurso CR2W");
        let table = |i: usize| -> Result<(usize, usize)> {
            Ok((
                b.u32(HEADER + i * 12)? as usize,
                b.u32(HEADER + i * 12 + 4)? as usize,
            ))
        };
        let (at, size) = table(0)?;
        let strings = b.part(at, size)?;
        let text = |at: u32| -> Result<String> {
            let rest = strings.get(at as usize..).context("texto fora da tabela")?;
            let end = rest.iter().position(|c| *c == 0).context("texto sem fim")?;
            Ok(String::from_utf8_lossy(&rest[..end]).into_owned())
        };
        let rows = |i: usize, size: usize| -> Result<Vec<usize>> {
            let (at, count) = table(i)?;
            b.part(at, count.checked_mul(size).context("tabela absurda")?)?;
            Ok((0..count).map(|n| at + n * size).collect())
        };
        let names = rows(1, 8)?
            .into_iter()
            .map(|at| text(b.u32(at)?))
            .collect::<Result<_>>()?;
        let imports = rows(2, 8)?.into_iter().map(|at| {
            Ok(Import {
                path: text(b.u32(at)?)?,
                class: b.u16(at + 4)?,
                flags: b.u16(at + 6)?,
            })
        });
        let properties = rows(3, 16)?
            .into_iter()
            .map(|at| Ok(b.part(at, 16)?.try_into()?));
        let objects = rows(4, 24)?.into_iter().map(|at| {
            let (size, from) = (b.u32(at + 8)? as usize, b.u32(at + 12)? as usize);
            Ok(Object {
                class: b.u16(at)?,
                flags: b.u16(at + 2)?,
                parent: b.u32(at + 4)?,
                template: b.u32(at + 16)?,
                data: b.part(from, size)?.to_vec(),
            })
        });
        let buffers = rows(5, 24)?.into_iter().map(|at| {
            Ok(Buffer {
                flags: b.u32(at)?,
                index: b.u32(at + 4)?,
                stored: b.u32(at + 12)?,
                size: b.u32(at + 16)?,
                crc: b.u32(at + 20)?,
            })
        });
        let embedded = rows(6, 16)?.into_iter().map(|at| {
            Ok(Embedded {
                import: b.u32(at)?,
                object: b.u32(at + 4)?,
                hash: b.u64(at + 8)?,
            })
        });
        Ok(Cr2w {
            version: b.u32(4)?,
            flags: b.u32(8)?,
            time: b.u64(12)?,
            build: b.u32(20)?,
            names,
            imports: imports.collect::<Result<_>>()?,
            properties: properties.collect::<Result<_>>()?,
            objects: objects.collect::<Result<_>>()?,
            buffers: buffers.collect::<Result<_>>()?,
            embedded: embedded.collect::<Result<_>>()?,
        })
    }

    pub fn write(&self) -> Result<Vec<u8>> {
        let mut strings = Vec::new();
        let mut at = Vec::new();
        for text in self
            .names
            .iter()
            .chain(self.imports.iter().map(|i| &i.path))
        {
            at.push(strings.len() as u32);
            strings.extend(text.as_bytes());
            strings.push(0);
        }
        let (name_at, import_at) = at.split_at(self.names.len());
        let mut parts: Vec<(Vec<u8>, usize)> = vec![(strings, 0)];
        parts[0].1 = parts[0].0.len();
        let names = self.names.iter().zip(name_at);
        let names = names.flat_map(|(n, at)| [*at, if n.is_empty() { 0 } else { name_hash(n) }]);
        parts.push((words(names), self.names.len()));
        let mut rows = Vec::new();
        for (i, at) in self.imports.iter().zip(import_at) {
            rows.extend(at.to_le_bytes());
            rows.extend(i.class.to_le_bytes());
            rows.extend(i.flags.to_le_bytes());
        }
        parts.push((rows, self.imports.len()));
        parts.push((self.properties.concat(), self.properties.len()));

        let tables: usize = parts.iter().map(|(b, _)| b.len()).sum();
        let after = self.objects.len() * 24 + self.buffers.len() * 24 + self.embedded.len() * 16;
        let mut end = START + tables + after;
        let mut rows = Vec::new();
        for o in &self.objects {
            rows.extend(o.class.to_le_bytes());
            rows.extend(o.flags.to_le_bytes());
            rows.extend(words([
                o.parent,
                u32::try_from(o.data.len())?,
                u32::try_from(end)?,
                o.template,
                0,
            ]));
            end += o.data.len();
        }
        parts.push((rows, self.objects.len()));
        let (objects_end, mut rows) = (end, Vec::new());
        for b in &self.buffers {
            rows.extend(words([
                b.flags,
                b.index,
                u32::try_from(end)?,
                b.stored,
                b.size,
                b.crc,
            ]));
            end += b.stored as usize;
        }
        parts.push((rows, self.buffers.len()));
        let mut rows = Vec::new();
        for e in &self.embedded {
            rows.extend(words([e.import, e.object]));
            rows.extend(e.hash.to_le_bytes());
        }
        parts.push((rows, self.embedded.len()));

        let mut head = b"CR2W".to_vec();
        head.extend(words([self.version, self.flags]));
        head.extend(self.time.to_le_bytes());
        head.extend(words([
            self.build,
            u32::try_from(objects_end)?,
            u32::try_from(end)?,
            UNSUMMED,
            6,
        ]));
        let mut from = START as u32;
        for i in 0..TABLES {
            match parts.get(i).filter(|(_, count)| *count > 0) {
                Some((bytes, count)) => {
                    head.extend(words([from, *count as u32, crc32(bytes)]));
                    from += bytes.len() as u32;
                }
                None => head.extend([0; 12]),
            }
        }
        let sum = crc32(&head);
        head[32..36].copy_from_slice(&sum.to_le_bytes());
        head.extend(parts.into_iter().flat_map(|(b, _)| b));
        head.extend(self.objects.iter().flat_map(|o| o.data.iter().copied()));
        Ok(head)
    }

    /// O número de um nome; acrescenta se ele ainda não existe.
    pub fn name(&mut self, text: &str) -> Result<u16> {
        let found = self.names.iter().position(|n| n == text);
        let i = found.unwrap_or_else(|| {
            self.names.push(text.into());
            self.names.len() - 1
        });
        Ok(u16::try_from(i)?)
    }

    pub fn name_of(&self, i: u16) -> &str {
        self.names.get(usize::from(i)).map_or("?", String::as_str)
    }
}

fn words(all: impl IntoIterator<Item = u32>) -> Vec<u8> {
    all.into_iter().flat_map(u32::to_le_bytes).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ida_e_volta() {
        let mut c = Cr2w {
            version: 195,
            flags: 0,
            time: 7,
            build: 1,
            names: vec![String::new(), "CMesh".into()],
            imports: vec![Import {
                path: "base\\a.mi".into(),
                class: 1,
                flags: 4,
            }],
            properties: vec![[0; 16]],
            objects: vec![Object {
                class: 1,
                flags: 0,
                parent: 0,
                template: 0,
                data: vec![0, 1, 2],
            }],
            buffers: vec![Buffer {
                flags: 0,
                index: 1,
                stored: 10,
                size: 20,
                crc: 3,
            }],
            embedded: vec![],
        };
        assert_eq!((c.name("CMesh").unwrap(), c.name("novo").unwrap()), (1, 2));
        let bytes = c.write().unwrap();
        assert_eq!(Cr2w::read(&bytes).unwrap(), c);
        for cut in [3, 100, bytes.len() - 1] {
            assert!(Cr2w::read(&bytes[..cut]).is_err(), "{cut}");
        }
    }

    #[test]
    fn contas_conhecidas() {
        assert_eq!(name_hash("cookingPlatform"), 0x6B6B_1331);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
}

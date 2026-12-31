//! O pacote `.archive`, versão 12: cabeçalho, os trechos de cada recurso e, no fim, o índice.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};

use crate::hash::crc64;
use crate::kraken::{Kraken, MAGIC};

const VERSION: u32 = 12;
const HEADER: usize = 0xAC;
const ENTRY: usize = 56;
/// O índice começa numa página nova.
const PAGE: usize = 4096;

/// Um recurso, como está no índice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub hash: u64,
    pub time: u64,
    /// Quantos buffers são lidos junto com o arquivo principal: todos, ou nenhum quando cada um só é lido se for usado.
    pub together: u32,
    segments: (u32, u32),
    dependencies: (u32, u32),
    pub sha1: [u8; 20],
}

/// Onde um trecho está. Tamanhos iguais = sem compressão.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    pub offset: u64,
    pub stored: u32,
    pub size: u32,
}

/// Um recurso inteiro: o primeiro trecho é o arquivo, aberto; os outros são os buffers dele, como foram guardados.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Resource {
    pub main: Vec<u8>,
    /// (guardado, tamanho aberto)
    pub buffers: Vec<(Vec<u8>, u32)>,
    /// Os buffers são lidos só quando usados, como nos arquivos de aparência (`.app`).
    pub on_demand: bool,
    pub dependencies: Vec<u64>,
}

pub struct Archive {
    file: File,
    pub entries: Vec<Entry>,
    segments: Vec<Segment>,
    dependencies: Vec<u64>,
    by_hash: HashMap<u64, usize>,
}

fn u32_at(b: &[u8], at: usize) -> Result<u32> {
    let part = b.get(at..at + 4).context("índice cortado")?;
    Ok(u32::from_le_bytes(part.try_into()?))
}

fn u64_at(b: &[u8], at: usize) -> Result<u64> {
    let part = b.get(at..at + 8).context("índice cortado")?;
    Ok(u64::from_le_bytes(part.try_into()?))
}

impl Archive {
    pub fn open(path: &Path) -> Result<Self> {
        let mut file = File::open(path).with_context(|| path.display().to_string())?;
        let total = file.metadata()?.len();
        let mut head = [0; HEADER];
        file.read_exact(&mut head).context("pequeno demais")?;
        ensure!(&head[..4] == b"RDAR", "não é um .archive");
        let version = u32_at(&head, 4)?;
        ensure!(version == VERSION, "versão {version}, esperava {VERSION}");
        let (at, size) = (u64_at(&head, 8)?, u64::from(u32_at(&head, 16)?));
        ensure!(
            at.checked_add(size).is_some_and(|end| end <= total),
            "índice fora do arquivo"
        );
        let mut index = vec![0; size as usize];
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut index)?;
        ensure!(
            size >= 28 && u64_at(&index, 8)? == crc64(&index[16..]),
            "o índice não confere"
        );
        let [files, segs, deps] = [16, 20, 24].map(|at| u32_at(&index, at).unwrap_or(0) as usize);
        let wanted = 28 + files * ENTRY + segs * 16 + deps * 8;
        ensure!(index.len() >= wanted, "índice cortado");

        let mut entries = Vec::with_capacity(files);
        for i in 0..files {
            let b = &index[28 + i * ENTRY..][..ENTRY];
            entries.push(Entry {
                hash: u64_at(b, 0)?,
                time: u64_at(b, 8)?,
                together: u32_at(b, 16)?,
                segments: (u32_at(b, 20)?, u32_at(b, 24)?),
                dependencies: (u32_at(b, 28)?, u32_at(b, 32)?),
                sha1: b[36..56].try_into()?,
            });
        }
        let at = 28 + files * ENTRY;
        let segment = |i: usize| -> Result<Segment> {
            let at = at + i * 16;
            Ok(Segment {
                offset: u64_at(&index, at)?,
                stored: u32_at(&index, at + 8)?,
                size: u32_at(&index, at + 12)?,
            })
        };
        let segments = (0..segs).map(segment).collect::<Result<Vec<_>>>()?;
        let at = at + segs * 16;
        let dependencies = (0..deps)
            .map(|i| u64_at(&index, at + i * 8))
            .collect::<Result<_>>()?;
        let by_hash = entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.hash, i))
            .collect();
        Ok(Archive {
            file,
            entries,
            segments,
            dependencies,
            by_hash,
        })
    }

    pub fn find(&self, hash: u64) -> Option<&Entry> {
        self.by_hash.get(&hash).map(|i| &self.entries[*i])
    }

    pub fn segments(&self, entry: &Entry) -> &[Segment] {
        let (from, to) = entry.segments;
        self.segments
            .get(from as usize..to as usize)
            .unwrap_or_default()
    }

    fn stored(&self, segment: Segment) -> Result<Vec<u8>> {
        let mut bytes = vec![0; segment.stored as usize];
        let mut file = &self.file;
        file.seek(SeekFrom::Start(segment.offset))?;
        file.read_exact(&mut bytes)
            .context("trecho fora do arquivo")?;
        Ok(bytes)
    }

    /// Só o arquivo principal, aberto.
    pub fn main(&self, entry: &Entry, kraken: Option<&Kraken>) -> Result<Vec<u8>> {
        let first = self
            .segments(entry)
            .first()
            .context("recurso sem trechos")?;
        unpack(self.stored(*first)?, first.size, kraken)
    }

    pub fn read(&self, hash: u64, kraken: Option<&Kraken>) -> Result<Resource> {
        let entry = self
            .find(hash)
            .with_context(|| format!("{hash:016x} não está no pacote"))?;
        let rest = self.segments(entry).get(1..).unwrap_or_default();
        let (from, to) = entry.dependencies;
        Ok(Resource {
            main: self.main(entry, kraken)?,
            on_demand: entry.together == 0 && !rest.is_empty(),
            buffers: rest
                .iter()
                .map(|s| Ok((self.stored(*s)?, s.size)))
                .collect::<Result<_>>()?,
            dependencies: self
                .dependencies
                .get(from as usize..to as usize)
                .unwrap_or_default()
                .to_vec(),
        })
    }
}

/// Abre um trecho guardado.
pub fn unpack(stored: Vec<u8>, size: u32, kraken: Option<&Kraken>) -> Result<Vec<u8>> {
    if !stored.starts_with(MAGIC) {
        return Ok(stored);
    }
    let Some(kraken) = kraken else {
        bail!("o trecho está comprimido: diga a pasta do jogo");
    };
    let open = kraken.open(&stored)?;
    ensure!(
        open.len() == size as usize,
        "o trecho aberto não tem o tamanho do índice"
    );
    Ok(open)
}

/// Escreve um pacote novo, sem comprimir o arquivo principal. Os recursos vão em ordem de número, como nos do jogo.
pub fn write(path: &Path, resources: &[(u64, Resource)]) -> Result<()> {
    let mut all: Vec<_> = resources.iter().collect();
    all.sort_by_key(|(hash, _)| *hash);
    ensure!(
        all.windows(2).all(|w| w[0].0 != w[1].0),
        "dois recursos com o mesmo caminho"
    );
    let mut out = vec![0; HEADER];
    let (mut entries, mut segments, mut dependencies) = (Vec::new(), Vec::new(), Vec::new());
    let mut counts = (0u32, 0u32);
    for (hash, r) in all {
        let first = counts;
        let mut put = |stored: &[u8], size: u32| {
            segments.extend((out.len() as u64).to_le_bytes());
            segments.extend((stored.len() as u32).to_le_bytes());
            segments.extend(size.to_le_bytes());
            out.extend(stored);
            counts.0 += 1;
        };
        put(&r.main, u32::try_from(r.main.len())?);
        for (stored, size) in &r.buffers {
            put(stored, *size);
        }
        for d in &r.dependencies {
            dependencies.extend(d.to_le_bytes());
            counts.1 += 1;
        }
        entries.extend(hash.to_le_bytes());
        entries.extend(0u64.to_le_bytes());
        let together = if r.on_demand {
            0
        } else {
            r.buffers.len() as u32
        };
        for v in [together, first.0, counts.0, first.1, counts.1] {
            entries.extend(v.to_le_bytes());
        }
        // o jogo não confere o SHA-1
        entries.extend([0; 20]);
    }
    out.resize(out.len().next_multiple_of(PAGE), 0);
    let at = out.len();
    let mut body = Vec::new();
    for n in [resources.len() as u32, counts.0, counts.1] {
        body.extend(n.to_le_bytes());
    }
    body.extend(entries);
    body.extend(segments);
    body.extend(dependencies);
    out.extend(8u32.to_le_bytes());
    out.extend((body.len() as u32 + 8).to_le_bytes());
    out.extend(crc64(&body).to_le_bytes());
    out.extend(&body);
    let size = (out.len() - at) as u32;
    out.resize(out.len().next_multiple_of(PAGE), 0);
    let total = out.len() as u64;
    out[..4].copy_from_slice(b"RDAR");
    out[4..8].copy_from_slice(&VERSION.to_le_bytes());
    out[8..16].copy_from_slice(&(at as u64).to_le_bytes());
    out[16..20].copy_from_slice(&size.to_le_bytes());
    out[32..40].copy_from_slice(&total.to_le_bytes());
    // Só troca o arquivo de antes depois de escrever tudo.
    let half = path.with_extension("parte");
    File::create(&half)?.write_all(&out)?;
    std::fs::rename(&half, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("mb-archive-{}-{name}.archive", std::process::id()))
    }

    #[test]
    fn ida_e_volta() {
        let path = temp("ida");
        let one = Resource {
            main: b"CR2W um".to_vec(),
            buffers: vec![(vec![7; 900], 900), (Vec::new(), 0)],
            dependencies: vec![5, 6],
            on_demand: true,
        };
        let two = Resource {
            main: vec![1; 5000],
            ..Resource::default()
        };
        write(&path, &[(9, one.clone()), (3, two.clone())]).unwrap();
        let a = Archive::open(&path).unwrap();
        assert_eq!(a.entries.iter().map(|e| e.hash).collect::<Vec<_>>(), [3, 9]);
        assert_eq!(a.read(9, None).unwrap(), one);
        assert_eq!(a.read(3, None).unwrap(), two);
        assert!(a.read(4, None).is_err());
        drop(a);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn recusa_o_que_esta_estragado() {
        let path = temp("ruim");
        write(
            &path,
            &[(
                1,
                Resource {
                    main: vec![2; 50],
                    ..Resource::default()
                },
            )],
        )
        .unwrap();
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[PAGE + 30] ^= 1;
        std::fs::write(&path, &bytes).unwrap();
        assert!(Archive::open(&path).is_err());
        std::fs::write(&path, b"RDAR").unwrap();
        assert!(Archive::open(&path).is_err());
        std::fs::remove_file(&path).unwrap();
        let twice = [(1, Resource::default()), (1, Resource::default())];
        assert!(write(&path, &twice).is_err());
    }
}

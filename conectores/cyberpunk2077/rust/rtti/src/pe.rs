//! Leitor mínimo de PE x64: monta em memória a imagem como o Windows a carregaria (sem relocar nem executar).

use std::fmt;

/// Erro ao interpretar um executável.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeError(pub &'static str);

impl fmt::Display for PeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "executável inválido: {}", self.0)
    }
}

impl std::error::Error for PeError {}

/// Uma seção do executável.
#[derive(Debug, Clone)]
pub struct Section {
    pub name: String,
    pub rva: u32,
    pub size: u32,
}

/// Imagem mapeada por RVA.
pub struct PeImage {
    pub base: u64,
    pub timestamp: u32,
    pub sections: Vec<Section>,
    /// Tabela de funções (`.pdata`): início e fim, em RVA, em ordem.
    pub functions: Vec<(u32, u32)>,
    pub bytes: Vec<u8>,
}

fn get<const N: usize>(d: &[u8], at: usize) -> Option<[u8; N]> {
    d.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    get(d, at).map(u16::from_le_bytes)
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    get(d, at).map(u32::from_le_bytes)
}

impl PeImage {
    /// Interpreta o conteúdo do arquivo.
    pub fn parse(file: &[u8]) -> Result<PeImage, PeError> {
        Self::parse_inner(file).ok_or(PeError("cabeçalho truncado"))?
    }

    fn parse_inner(file: &[u8]) -> Option<Result<PeImage, PeError>> {
        if file.get(..2)? != b"MZ" {
            return Some(Err(PeError("sem MZ")));
        }
        let pe = u32_at(file, 0x3C)? as usize;
        if file.get(pe..pe + 4)? != b"PE\0\0" {
            return Some(Err(PeError("sem PE")));
        }
        let count = u16_at(file, pe + 6)? as usize;
        let timestamp = u32_at(file, pe + 8)?;
        let opt = pe + 24;
        if u16_at(file, opt)? != 0x20B {
            return Some(Err(PeError("não é de 64 bits")));
        }
        let base = get(file, opt + 24).map(u64::from_le_bytes)?;
        let image_size = u32_at(file, opt + 56)? as usize;
        if image_size > 1 << 30 {
            return Some(Err(PeError("imagem grande demais")));
        }
        let mut bytes = vec![0u8; image_size];
        let headers = (u32_at(file, opt + 60)? as usize)
            .min(file.len())
            .min(image_size);
        bytes[..headers].copy_from_slice(&file[..headers]);

        let table = opt + u16_at(file, pe + 20)? as usize;
        let mut sections = Vec::with_capacity(count);
        for i in 0..count {
            let h = table + i * 40;
            let raw_name: [u8; 8] = get(file, h)?;
            let size = u32_at(file, h + 8)?;
            let rva = u32_at(file, h + 12)?;
            let raw_size = u32_at(file, h + 16)? as usize;
            let raw = u32_at(file, h + 20)? as usize;
            let n = raw_size.min(size as usize);
            let (Some(src), Some(dst)) = (
                file.get(raw..raw + n),
                bytes.get_mut(rva as usize..rva as usize + n),
            ) else {
                return Some(Err(PeError("seção fora do arquivo")));
            };
            dst.copy_from_slice(src);
            sections.push(Section {
                name: String::from_utf8_lossy(&raw_name)
                    .trim_end_matches('\0')
                    .to_string(),
                rva,
                size,
            });
        }

        // Diretório 3: tabela de exceções, 12 bytes por função.
        let (dir, dir_size) = (
            u32_at(file, opt + 112 + 24)? as usize,
            u32_at(file, opt + 116 + 24)? as usize,
        );
        let mut functions: Vec<(u32, u32)> = bytes
            .get(dir..dir + dir_size)
            .unwrap_or_default()
            .as_chunks::<12>()
            .0
            .iter()
            .filter_map(|c| Some((u32_at(c, 0)?, u32_at(c, 4)?)))
            .filter(|(a, b)| a < b)
            .collect();
        functions.sort_unstable();
        Some(Ok(PeImage {
            base,
            timestamp,
            sections,
            functions,
            bytes,
        }))
    }

    /// Seção pelo número do mapa do ligador (1 = primeira).
    pub fn section(&self, number: usize) -> Option<&Section> {
        self.sections.get(number.checked_sub(1)?)
    }

    pub fn u32(&self, rva: u32) -> Option<u32> {
        u32_at(&self.bytes, rva as usize)
    }

    pub fn u64(&self, rva: u32) -> Option<u64> {
        get(&self.bytes, rva as usize).map(u64::from_le_bytes)
    }

    /// Ponteiro absoluto (com a base preferida) → RVA, se cair dentro da imagem.
    pub fn to_rva(&self, va: u64) -> Option<u32> {
        let d = va.checked_sub(self.base)?;
        (d < self.bytes.len() as u64).then_some(d as u32)
    }

    /// Texto ASCII terminado em zero.
    pub fn cstr(&self, rva: u32) -> Option<&str> {
        let b = self.bytes.get(rva as usize..)?;
        let n = b.iter().take(256).position(|c| *c == 0)?;
        let s = std::str::from_utf8(&b[..n]).ok()?;
        s.bytes().all(|c| (0x20..0x7F).contains(&c)).then_some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_garbage_without_panicking() {
        assert!(PeImage::parse(b"").is_err());
        assert!(PeImage::parse(b"MZ").is_err());
        let mut f = vec![0u8; 0x200];
        f[..2].copy_from_slice(b"MZ");
        f[0x3C] = 0x80;
        f[0x80..0x84].copy_from_slice(b"PE\0\0");
        assert_eq!(PeImage::parse(&f).err(), Some(PeError("não é de 64 bits")));
        f[0x3C..0x40].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(PeImage::parse(&f).is_err());
    }
}

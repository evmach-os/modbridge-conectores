//! As peças de uma aparência compilada (RedPackage v4), só o que é preciso para trocar os recursos que elas usam. Tudo é
//! trocado no lugar: nada muda de tamanho, e o que não conhecemos continua como estava.

use anyhow::{Context, Result, ensure};

/// Uma peça: a classe e onde estão os campos (nome, tipo, endereço).
#[derive(Debug, Clone)]
pub struct Piece {
    pub class: String,
    pub fields: Vec<(String, String, usize)>,
}

impl Piece {
    pub fn field(&self, name: &str) -> Option<usize> {
        self.fields.iter().find(|f| f.0 == name).map(|f| f.2)
    }
}

pub struct Package {
    pub bytes: Vec<u8>,
    /// Onde está o número de cada recurso usado.
    references: Vec<usize>,
    pub names: Vec<String>,
    pub pieces: Vec<Piece>,
}

impl Package {
    pub fn read(bytes: Vec<u8>) -> Result<Self> {
        let mut p = Package {
            bytes,
            references: Vec::new(),
            names: Vec::new(),
            pieces: Vec::new(),
        };
        ensure!(p.bytes.first() == Some(&4), "versão de peças desconhecida");
        let base = 36 + 8 * p.u32(4)?;
        let at: Vec<usize> = (0..6)
            .map(|i| Ok(base + p.u32(8 + i * 4)?))
            .collect::<Result<_>>()?;
        ensure!(
            at.is_sorted_by_key(|v| *v) || at[4] >= at[3],
            "tabelas fora de ordem"
        );
        for row in (at[0]..at[1]).step_by(4) {
            let from = base + (p.u32(row)? & 0x7F_FFFF);
            ensure!(from + 8 <= p.bytes.len(), "referência fora do arquivo");
            p.references.push(from);
        }
        for row in (at[2]..at[3]).step_by(4) {
            let from = base + (p.u32(row)? & 0x7F_FFFF);
            let rest = p.bytes.get(from..).context("nome fora do arquivo")?;
            let end = rest.iter().position(|c| *c == 0).context("nome sem fim")?;
            p.names
                .push(String::from_utf8_lossy(&rest[..end]).into_owned());
        }
        for row in (at[4]..at[5]).step_by(8) {
            let (class, from) = (p.name(p.u32(row)?)?, base + p.u32(row + 4)?);
            let mut fields = Vec::new();
            for f in 0..p.u16(from)? {
                let f = from + 2 + f * 8;
                fields.push((
                    p.name(p.u16(f)?)?,
                    p.name(p.u16(f + 2)?)?,
                    from + p.u32(f + 4)?,
                ));
            }
            p.pieces.push(Piece { class, fields });
        }
        Ok(p)
    }

    fn part(&self, at: usize, n: usize) -> Result<&[u8]> {
        self.bytes.get(at..at + n).context("peças cortadas")
    }
    pub fn u16(&self, at: usize) -> Result<usize> {
        Ok(u16::from_le_bytes(self.part(at, 2)?.try_into()?).into())
    }
    fn u32(&self, at: usize) -> Result<usize> {
        Ok(u32::from_le_bytes(self.part(at, 4)?.try_into()?) as usize)
    }
    pub fn name(&self, i: usize) -> Result<String> {
        self.names.get(i).cloned().context("nome fora da tabela")
    }

    /// Os números dos recursos usados.
    pub fn references(&self) -> Vec<u64> {
        let one = |at: &usize| {
            self.bytes[*at..at + 8]
                .try_into()
                .map_or(0, u64::from_le_bytes)
        };
        self.references.iter().map(one).collect()
    }

    pub fn set_reference(&mut self, i: usize, hash: u64) -> Result<()> {
        let at = *self.references.get(i).context("referência não existe")?;
        self.bytes[at..at + 8].copy_from_slice(&hash.to_le_bytes());
        Ok(())
    }
}

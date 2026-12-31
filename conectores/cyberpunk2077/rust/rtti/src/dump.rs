//! Despejo de tipos (só debug): um texto com todos os tipos do jogo aberto, para comparar versões e conferir nomes.
//! O arquivo é do usuário e não vai para o repositório.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};

use crate::memory::Memory;
use crate::rtti::{KIND_BITFIELD, KIND_CLASS, KIND_ENUM, KINDS, Rtti};
use crate::version::GameVersion;

/// Texto do despejo, em ordem alfabética.
pub fn text<M: Memory>(rtti: &Rtti<M>) -> Option<String> {
    let types = rtti.all_types()?;
    let label = |hash: u64| rtti.name(hash).unwrap_or_else(|| format!("#{hash:016x}"));
    let by_addr: HashMap<u64, u64> = types.iter().map(|(name, addr)| (*addr, *name)).collect();
    let type_name = |addr: u64| {
        by_addr
            .get(&addr)
            .map_or_else(|| "?".to_string(), |n| label(*n))
    };
    let mut named: Vec<(String, u64)> = types.iter().map(|(n, a)| (label(*n), *a)).collect();
    named.sort();

    let mut out = String::new();
    for (name, addr) in named {
        let kind = rtti.kind(addr);
        let kind_name = kind.map_or("?", |k| KINDS[usize::from(k)]);
        match kind {
            Some(KIND_CLASS) => {
                let Some(c) = rtti.class(addr) else {
                    let _ = writeln!(out, "Class {name} (ilegível)");
                    continue;
                };
                let parent = if c.parent == 0 {
                    String::new()
                } else {
                    format!(" : {}", type_name(c.parent))
                };
                let _ = writeln!(
                    out,
                    "Class {name}{parent} tamanho={:#x} flags={:#x}",
                    c.size, c.flags
                );
                for p in &c.properties {
                    let _ = writeln!(
                        out,
                        "  +{:#x} {} : {} flags={:#x}",
                        p.offset,
                        label(p.name),
                        type_name(p.type_addr),
                        p.flags
                    );
                }
            }
            Some(KIND_ENUM) => {
                let _ = writeln!(out, "Enum {name}");
                for (item, value) in rtti.enum_items(addr).unwrap_or_default() {
                    let _ = writeln!(out, "  {item} = {value}");
                }
            }
            Some(KIND_BITFIELD) | Some(1) | Some(4) | None => {
                let _ = writeln!(out, "{kind_name} {name}");
            }
            // Vetores, referências e ponteiros: já aparecem no tipo das propriedades.
            Some(_) => {}
        }
    }
    Some(out)
}

/// Grava `cyberpunk-<versão>-tipos.txt` em `dir`.
pub fn write<M: Memory>(rtti: &Rtti<M>, dir: &Path, v: &GameVersion) -> io::Result<PathBuf> {
    let text = text(rtti).ok_or_else(|| io::Error::other("registro de tipos ilegível"))?;
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("cyberpunk-{}-tipos.txt", v.name));
    std::fs::write(&path, text)?;
    Ok(path)
}

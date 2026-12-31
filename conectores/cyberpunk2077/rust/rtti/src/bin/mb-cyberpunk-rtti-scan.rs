//! Analisador estático do executável do Cyberpunk 2077: refaz cada endereço da tabela de versões e mostra a evidência.
//!
//! Uso: `mb-cyberpunk-rtti-scan "<pasta do jogo>/bin/x64"`. Só lê o disco: não abre o jogo e não grava nada.
//! Sai com 0 se tudo bateu, 1 se faltou algo e 2 se a análise não pôde ser feita.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use mb_cyberpunk_rtti::game::KNOWN_CLASSES;
use mb_cyberpunk_rtti::names::cname;
use mb_cyberpunk_rtti::pe::PeImage;
use mb_cyberpunk_rtti::symbols::SymbolMap;
use mb_cyberpunk_rtti::version::{self, GameVersion};
use mb_loader::pattern_scan::Pattern;

/// Como achar um endereço.
enum How {
    /// Nome decorado, pelo SHA-256 no mapa oficial.
    Symbol(&'static str),
    /// Um dos poucos símbolos com nome no mapa oficial.
    Named(&'static str),
    /// Assinatura única no código; o endereço sai do deslocamento em `.1`, relativo ao fim da instrução em `.2`.
    Signature(&'static str, usize, usize),
    /// Tabela virtual que contém, na posição `.1`, a função com a assinatura `.0`; `.2` é a da classe base, que
    /// a repete.
    TableOf(&'static str, u32, Option<&'static str>),
}

type Field = (&'static str, How, fn(&GameVersion) -> u32);

const TYPE_SYSTEM: &str = "80 3D ?? ?? ?? ?? 00 48 89 5C 24 20 75 ?? 48 8D 1D ?? ?? ?? ?? C6 05 ?? ?? ?? ?? 01 48 8B CB E8";

const FIELDS: &[Field] = &[
    ("type_system", How::Signature(TYPE_SYSTEM, 17, 21), |v| {
        v.type_system
    }),
    (
        "type_system_ready",
        How::Signature(TYPE_SYSTEM, 2, 7),
        |v| v.type_system_ready,
    ),
    (
        "type_system_vtable",
        How::TableOf(
            "40 55 57 48 83 EC 28 48 8B FA 48 8B E9 48 85 D2 75 09 33 C0 48 83 C4 28 5F 5D C3 E8 ?? ?? ?? ?? 48 8B D7 48 8B CD E8 ?? ?? ?? ?? 48 85 C0 0F 85",
            0,
            None,
        ),
        |v| v.type_system_vtable,
    ),
    (
        "name_pool",
        How::Signature(
            "C6 05 ?? ?? ?? ?? 00 33 DB 48 89 05 ?? ?? ?? ?? 33 D2",
            2,
            7,
        ),
        |v| v.name_pool,
    ),
    (
        "engine",
        How::Symbol("?GEngine@@3PEAVCBaseEngine@@EA"),
        |v| v.engine,
    ),
    (
        "tick",
        How::Named("CBaseEngine::ProcessBaseLoopFrame"),
        |v| v.tick,
    ),
    ("vt_engine", How::Symbol("??_7CGameEngine@@6B@"), |v| {
        v.vt_engine
    }),
    (
        "vt_game_instance",
        How::TableOf(
            "48 89 5C 24 08 48 89 54 24 10 57 48 83 EC 40 F6 42 70 01 48 8B DA 48 8B F9 75 ?? 48 83 C1 08",
            1,
            Some("??_7IGameInstance@game@@6B@"),
        ),
        |v| v.vt_game_instance,
    ),
    (
        "vt_entity_registry",
        How::Symbol("??_7RuntimeEntityRegistry@world@@6B@"),
        |v| v.vt_entity_registry,
    ),
    (
        "vt_player_system",
        How::TableOf(
            "48 89 5C 24 08 48 89 74 24 10 57 48 83 EC 20 48 8B F9 48 8B F2 48 81 C1 90 05 06 00 E8 ?? ?? ?? ?? 48 8B 87 80 05 06 00",
            0x228 / 8,
            None,
        ),
        |v| v.vt_player_system,
    ),
    (
        "vt_camera_system",
        How::Symbol("??_7CameraSystem@game@@6B@"),
        |v| v.vt_camera_system,
    ),
    (
        "vt_stat_pools",
        How::Symbol("??_7StatPoolsSystem@game@@6B@"),
        |v| v.vt_stat_pools,
    ),
    (
        "vt_transactions",
        How::Symbol("??_7TransactionSystem@game@@6B@"),
        |v| v.vt_transactions,
    ),
];

/// Formatos que a leitura supõe, cada um com o trecho de código do jogo que os usa.
const LAYOUTS: &[(&str, &str)] = &[
    (
        "nomes: balde = hash & 0x7FFFF em +0x18, próximo em +8",
        "48 8B C7 25 FF FF 07 00 48 8B 44 C3 18 48 85 C0 74 0E 48 39 38",
    ),
    (
        "classes: propriedades sobrescritas em +0x38, quantidade em +0x44, classe de cima em +0x10",
        "48 8B 49 10 48 85 C9 0F 84 ?? ?? ?? ?? 48 89 74 24 40 8B 72 0C E8",
    ),
    (
        "câmera ativa em +0x500",
        "48 FF 02 4D 85 C0 74 0F 48 8D 91 00 05 00 00 49 8B C8 E9",
    ),
    (
        "registro de entidades: mapa em +0x50, trava em +0x48",
        "48 8B E9 49 8B D8 48 83 C1 48 48 8B F2 E8 ?? ?? ?? ?? 83 7D 58 00",
    ),
    (
        "jogador local: contador em +0x60588",
        "48 8B 87 80 05 06 00 48 89 06 48 8B 87 88 05 06 00 48 89 46 08",
    ),
    (
        "vida: hash de (entidade, barra)",
        "48 BA 95 E9 D1 5B 93 A7 A4 C6 44 33 C8 41 8B 02 41 69 C9 C3 47 A7 46",
    ),
];

struct Scan<'a> {
    image: &'a PeImage,
    symbols: Option<&'a SymbolMap>,
}

impl Scan<'_> {
    /// Conteúdo e início da seção de código.
    fn code(&self) -> Option<(&[u8], u32)> {
        let s = self.image.sections.iter().find(|s| s.name == ".text")?;
        Some((
            self.image
                .bytes
                .get(s.rva as usize..(s.rva + s.size) as usize)?,
            s.rva,
        ))
    }

    fn unique(&self, signature: &str) -> Result<u32, String> {
        let p = Pattern::parse(signature).map_err(|e| e.to_string())?;
        let (code, start) = self.code().ok_or("sem seção de código")?;
        p.find_unique(code)
            .map(|at| start + at as u32)
            .map_err(|e| e.to_string())
    }

    fn symbol(&self, found: Option<(u16, u32)>) -> Result<u32, String> {
        let (section, offset) = found.ok_or("não está no mapa oficial")?;
        let s = self
            .image
            .section(section.into())
            .ok_or("seção inválida no mapa")?;
        Ok(s.rva + offset)
    }

    fn locate(&self, how: &How) -> Result<(u32, String), String> {
        let map = || self.symbols.ok_or_else(|| "sem mapa oficial".to_string());
        match how {
            How::Symbol(name) => Ok((
                self.symbol(map()?.find(name))?,
                format!("mapa oficial, {name}"),
            )),
            How::Named(name) => {
                let hit = map()?
                    .named
                    .iter()
                    .find(|n| n.0 == *name)
                    .map(|n| (n.1, n.2));
                Ok((self.symbol(hit)?, format!("mapa oficial, {name}")))
            }
            How::Signature(text, disp, end) => {
                let at = self.unique(text)?;
                let d = self
                    .image
                    .u32(at + *disp as u32)
                    .ok_or("assinatura no fim da imagem")? as i32;
                let to = (at + *end as u32)
                    .checked_add_signed(d)
                    .ok_or("endereço fora da imagem")?;
                Ok((to, format!("assinatura única em {at:#x}")))
            }
            How::TableOf(text, slot, base) => {
                let function = self.unique(text)?;
                let base = base.and_then(|b| self.symbol(self.symbols?.find(b)).ok());
                let wanted = (self.image.base + u64::from(function)).to_le_bytes();
                let s = self
                    .image
                    .sections
                    .iter()
                    .find(|s| s.name == ".rdata")
                    .ok_or("sem .rdata")?;
                let data = &self.image.bytes[s.rva as usize..(s.rva + s.size) as usize];
                let hits: Vec<u32> = data
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| **c == wanted)
                    .map(|(i, _)| s.rva + i as u32 * 8 - slot * 8)
                    .filter(|t| Some(*t) != base)
                    .collect();
                match hits[..] {
                    [one] => Ok((
                        one,
                        format!("única tabela com a função {function:#x} na posição {slot}"),
                    )),
                    _ => Err(format!("{} tabelas com a função {function:#x}", hits.len())),
                }
            }
        }
    }

    /// Pares (texto, hash) reais: uma constante de 64 bits no código, com o `lea` do texto a até 48 bytes dela.
    fn name_pairs(&self) -> BTreeMap<String, u32> {
        let mut pairs = BTreeMap::new();
        let Some((code, start)) = self.code() else {
            return pairs;
        };
        let text_at = |at: usize| -> Option<&str> {
            let [rex @ (0x48 | 0x4C), 0x8D, modrm] = *code.get(at..at + 3)?.first_chunk::<3>()?
            else {
                return None;
            };
            if modrm & 0xC7 != 5 || rex & 0xB != 8 {
                return None;
            }
            let disp = i32::from_le_bytes(code.get(at + 3..at + 7)?.try_into().ok()?);
            self.image
                .cstr((start + at as u32 + 7).checked_add_signed(disp)?)
                .filter(|s| (4..200).contains(&s.len()))
        };
        for i in 0..code.len().saturating_sub(10) {
            if !matches!(code[i], 0x48 | 0x49) || code[i + 1] & 0xF8 != 0xB8 {
                continue;
            }
            let value = u64::from_le_bytes(code[i + 2..i + 10].try_into().expect("8 bytes"));
            if value >> 40 == 0 || value >> 40 == 0xFF_FFFF {
                continue;
            }
            for at in i.saturating_sub(48)..i + 48 {
                if let Some(text) = text_at(at).filter(|t| cname(t) == value) {
                    pairs.insert(text.to_string(), start + i as u32);
                    break;
                }
            }
        }
        pairs
    }

    /// O código que registra a classe passa o nome e, logo depois, o tamanho (`mov r8d, imm32`).
    fn class_size(&self, name: &str, size: u32) -> bool {
        let Some((code, start)) = self.code() else {
            return false;
        };
        let mut mov = vec![0x41, 0xB8];
        mov.extend(size.to_le_bytes());
        (0..code.len().saturating_sub(7)).any(|i| {
            code[i] == 0x48
                && code[i + 1] == 0x8D
                && code[i + 2] == 0x0D
                && {
                    let disp =
                        i32::from_le_bytes([code[i + 3], code[i + 4], code[i + 5], code[i + 6]]);
                    (start + i as u32 + 7)
                        .checked_add_signed(disp)
                        .and_then(|r| self.image.cstr(r))
                        == Some(name)
                }
                && code[i..(i + 128).min(code.len())]
                    .windows(6)
                    .any(|w| w == mov)
        })
    }

    /// Espécie que a tabela virtual do tipo devolve.
    fn kind(&self, decorated: &str) -> Option<u8> {
        let table = self.symbol(self.symbols?.find(decorated)).ok()?;
        let f = self.image.to_rva(self.image.u64(table + 0x20)?)? as usize;
        match self.image.bytes.get(f..f + 3)? {
            [0xB0, k, 0xC3] => Some(*k),
            _ => None,
        }
    }
}

/// Bits de informação por byte: perto de 8 = cifrado ou comprimido.
fn entropy(data: &[u8]) -> f64 {
    let mut count = [0u64; 256];
    for b in data {
        count[usize::from(*b)] += 1;
    }
    let total = data.len().max(1) as f64;
    count
        .iter()
        .filter(|c| **c > 0)
        .map(|c| *c as f64 / total)
        .map(|p| -p * p.log2())
        .sum()
}

fn run(dir: &Path) -> Result<bool, String> {
    let exe = dir.join("Cyberpunk2077.exe");
    let file = std::fs::read(&exe).map_err(|e| format!("{}: {e}", exe.display()))?;
    let sha = version::sha256_hex(&file);
    let image = PeImage::parse(&file).map_err(|e| e.to_string())?;
    drop(file);
    let known = version::find(&sha);
    println!("SHA-256     {sha}");
    println!("compilação  {:08x}", image.timestamp);
    println!(
        "versão      {}",
        known.map_or("desconhecida (os endereços abaixo são candidatos)", |v| v
            .name)
    );

    let scan = Scan {
        image: &image,
        symbols: None,
    };
    let (code, _) = scan.code().ok_or("sem seção .text")?;
    let bits = entropy(code);
    println!(
        "código      {:.1} MB, {} funções, {bits:.2} bits por byte",
        code.len() as f64 / 1e6,
        image.functions.len()
    );
    if bits > 7.5 || image.functions.len() < 1000 {
        return Err("a seção de código parece cifrada ou compactada; a análise para aqui".into());
    }

    let symbols = std::fs::read_to_string(dir.join("cyberpunk2077_addresses.json"))
        .ok()
        .and_then(|t| SymbolMap::parse(&t));
    let symbols = symbols.filter(|m| {
        println!(
            "mapa        {} símbolos, compilação {:08x}",
            m.len(),
            m.timestamp
        );
        m.timestamp == image.timestamp
    });
    if symbols.is_none() {
        println!("mapa        ausente ou de outra compilação: só as assinaturas valem");
    }
    let scan = Scan {
        image: &image,
        symbols: symbols.as_ref(),
    };
    let mut ok = true;
    let mut line = |good: bool, name: &str, detail: String| {
        ok &= good;
        println!(
            "{} {name:<20} {detail}",
            if good { "[ok]   " } else { "[FALTA]" }
        );
    };

    println!("\nEndereços");
    for (name, how, get) in FIELDS {
        match scan.locate(how) {
            Ok((rva, why)) => match known.map(get) {
                Some(expected) if expected != rva => line(
                    false,
                    name,
                    format!("{rva:#x}, a tabela diz {expected:#x} ({why})"),
                ),
                _ => line(true, name, format!("{rva:#x} ({why})")),
            },
            Err(why) => line(false, name, why),
        }
    }

    println!("\nHash de nomes (FNV-1a 64)");
    let pairs = scan.name_pairs();
    line(
        pairs.len() >= 2,
        "pares no código",
        format!(
            "{} textos cujo hash calculado está ao lado deles",
            pairs.len()
        ),
    );
    for (text, at) in pairs.iter().take(5) {
        println!("         {:016x} {text} (em {at:#x})", cname(text));
    }

    println!("\nTamanho das classes, no código que as registra");
    for (name, size) in KNOWN_CLASSES {
        line(scan.class_size(name, *size), name, format!("{size:#x}"));
    }

    println!("\nEspécies de tipo");
    for (name, kind) in [("ClassType", 2), ("EnumType", 5), ("BitFieldType", 13)] {
        let found = scan.kind(&format!("??_7{name}@rtti@@6B@"));
        line(found == Some(kind), name, format!("{found:?}"));
    }

    println!("\nFormatos usados pela leitura");
    for (name, signature) in LAYOUTS {
        let p = Pattern::parse(signature).map_err(|e| e.to_string())?;
        let hits = p.find_all(code).len();
        println!(
            "{} {name} ({hits} trecho(s))",
            if hits > 0 { "[ok]   " } else { "[FALTA]" }
        );
        ok &= hits > 0;
    }
    Ok(ok)
}

fn main() -> ExitCode {
    let Some(dir) = std::env::args_os().nth(1) else {
        eprintln!("uso: mb-cyberpunk-rtti-scan \"<pasta do jogo>/bin/x64\"");
        return ExitCode::from(2);
    };
    match run(Path::new(&dir)) {
        Ok(true) => {
            println!("\nTudo bateu.");
            ExitCode::SUCCESS
        }
        Ok(false) => {
            println!("\nFaltou algo: não acrescente esta versão à tabela sem conferir.");
            ExitCode::from(1)
        }
        Err(e) => {
            eprintln!("erro: {e}");
            ExitCode::from(2)
        }
    }
}

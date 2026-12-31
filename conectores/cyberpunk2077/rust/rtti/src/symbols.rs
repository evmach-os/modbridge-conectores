//! Mapa de símbolos que o próprio jogo instala ao lado do executável (`cyberpunk2077_addresses.json`).
//!
//! Quase nenhum símbolo vem com nome, mas o "secondary hash" é o SHA-256 do nome decorado pelo compilador MSVC.
//! Quem sabe o nome acha o endereço. O arquivo só é lido do disco do usuário; nada dele entra no repositório.

use std::collections::HashMap;

use sha2::{Digest, Sha256};

/// Mapa hash → (seção, deslocamento).
pub struct SymbolMap {
    /// Data de compilação do executável a que o mapa pertence.
    pub timestamp: u32,
    by_hash: HashMap<[u8; 32], (u16, u32)>,
    /// Os poucos símbolos com nome legível: (nome, seção, deslocamento).
    pub named: Vec<(String, u16, u32)>,
}

/// Valor de `"chave": "valor"` em um objeto JSON raso.
fn field<'a>(obj: &'a str, key: &str) -> Option<&'a str> {
    let at = obj.find(&format!("\"{key}\""))? + key.len() + 2;
    let rest = obj[at..]
        .trim_start()
        .strip_prefix(':')?
        .trim_start()
        .strip_prefix('"')?;
    Some(&rest[..rest.find('"')?])
}

fn hex32(s: &str) -> Option<[u8; 32]> {
    let mut out = [0u8; 32];
    if s.len() != 64 || !s.is_ascii() {
        return None;
    }
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

impl SymbolMap {
    /// Interpreta o JSON (formato raso; um leitor geral gastaria memória demais com 1 milhão de objetos).
    pub fn parse(json: &str) -> Option<SymbolMap> {
        let start = json.find('[')?;
        let stamp = field(&json[..start], "Linker map timestamp")?;
        let timestamp = u32::from_str_radix(stamp.split_whitespace().next()?, 16).ok()?;
        let mut map = SymbolMap {
            timestamp,
            by_hash: HashMap::new(),
            named: Vec::new(),
        };
        for obj in json[start..].split('{').skip(1) {
            let (Some(hash), Some(offset)) = (
                field(obj, "secondary hash").and_then(hex32),
                field(obj, "offset"),
            ) else {
                continue;
            };
            let Some((sec, off)) = offset.split_once(':') else {
                continue;
            };
            let (Ok(sec), Ok(off)) = (u16::from_str_radix(sec, 16), u32::from_str_radix(off, 16))
            else {
                continue;
            };
            if let Some(name) = field(obj, "symbol") {
                map.named.push((name.to_string(), sec, off));
            }
            map.by_hash.insert(hash, (sec, off));
        }
        Some(map)
    }

    pub fn len(&self) -> usize {
        self.by_hash.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_hash.is_empty()
    }

    /// Endereço de um símbolo pelo nome decorado (ex.: `??_7ClassType@rtti@@6B@`).
    pub fn find(&self, decorated: &str) -> Option<(u16, u32)> {
        self.by_hash
            .get(<[u8; 32]>::from(Sha256::digest(decorated.as_bytes())).as_slice())
            .copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_by_decorated_name() {
        let hash: String = Sha256::digest(b"?A@@3HA")
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let json = format!(
            r#"{{"Linker map timestamp": "6b0dcf48 (data)", "Addresses": [
                {{"hash": "1", "offset": "0003:00001234", "secondary hash": "{hash}", "symbol": "a::A"}},
                {{"hash": "2", "offset": "ruim", "secondary hash": "{hash}"}}]}}"#
        );
        let map = SymbolMap::parse(&json).unwrap();
        assert_eq!((map.timestamp, map.len()), (0x6B0D_CF48, 1));
        assert_eq!(map.find("?A@@3HA"), Some((3, 0x1234)));
        assert_eq!(map.find("?B@@3HA"), None);
        assert_eq!(map.named, [("a::A".to_string(), 3, 0x1234)]);
        assert!(SymbolMap::parse("{}").is_none());
    }
}

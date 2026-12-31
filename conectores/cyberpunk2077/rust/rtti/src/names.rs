//! Hashes do motor, conferidos no código do executável (ver `conectores/cyberpunk2077/docs/rtti-notes.md`).

/// `CName`: FNV-1a de 64 bits. O motor estende o sinal de cada byte e trata vazio e "None" como 0.
pub const fn cname(text: &str) -> u64 {
    let b = text.as_bytes();
    if b.is_empty()
        || (b.len() == 4 && b[0] == b'N' && b[1] == b'o' && b[2] == b'n' && b[3] == b'e')
    {
        return 0;
    }
    let mut h = 0xCBF2_9CE4_8422_2325u64;
    let mut i = 0;
    while i < b.len() {
        h ^= b[i] as i8 as i64 as u64;
        h = h.wrapping_mul(0x100_0000_01B3);
        i += 1;
    }
    h
}

/// FNV-1a de 32 bits sobre bytes: a chave dos mapas do motor por ponteiro ou inteiro.
pub fn fnv32(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811C_9DC5, |h, b| {
        (h ^ u32::from(*b)).wrapping_mul(0x100_0193)
    })
}

/// Hash de balde de um `CName`: metade alta XOR metade baixa.
pub fn fold(name: u64) -> u32 {
    (name >> 32) as u32 ^ name as u32
}

/// `TweakDBID`: CRC32 do texto nos 32 bits baixos e o tamanho no byte seguinte.
pub fn tweak_id(text: &str) -> u64 {
    let mut crc = u32::MAX;
    for b in text.bytes() {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    u64::from(!crc) | ((text.len() as u64 & 0xFF) << 32)
}

/// Hash do par (entidade, tipo de barra) no mapa de barras de estado.
pub fn stat_pool(entity: u64, pool: u32) -> u32 {
    const M: u64 = 0xC6A4_A793_5BD1_E995;
    // A constante já inclui a última multiplicação do FNV-1a: o último byte só entra com XOR.
    let [a, b, c, last] = pool.to_le_bytes();
    let h = (fnv32(&[a, b, c]) ^ u32::from(last)).wrapping_mul(0x46A7_47C3);
    let mut k = u64::from(h).wrapping_mul(M);
    k = (k ^ (k >> 47)).wrapping_mul(M);
    k = (k ^ u64::from(entity as u32)).wrapping_mul(M);
    fnv32(&k.to_le_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cname_matches_pairs_found_in_the_executable() {
        // Pares (texto, constante) lidos lado a lado no código do jogo.
        assert_eq!(
            cname("serializationDeferredDataBuffer"),
            0x4F59_33FF_23A0_9DAA
        );
        assert_eq!(cname("DeferredDataBuffer"), 0x5951_DB71_ED72_6C44);
        assert_eq!(cname(""), 0);
        assert_eq!(cname("None"), 0);
        assert_ne!(cname("none"), 0);
    }

    #[test]
    fn stat_pool_matches_values_read_from_the_running_game() {
        // Jogador (entidade 1) no jogo aberto, versão 2.51.
        for (pool, hash) in [
            (15, 0x0E3C_F811),
            (16, 0xC8F9_2DE5),
            (17, 0xDA4B_BBBC),
            (22, 0x6D4B_1AA7),
            (4, 0x2E03_EA01),
        ] {
            assert_eq!(stat_pool(1, pool), hash, "barra {pool}");
        }
    }

    #[test]
    fn tweak_id_is_crc32_plus_length() {
        assert_eq!(tweak_id("123456789"), 0x9_CBF4_3926); // vetor de teste padrão do CRC32
        assert_eq!(tweak_id("AttachmentSlots.WeaponRight") >> 32, 27);
    }
}

//! As duas contas do formato: o nome de um recurso (FNV-1a) e a conferência do índice (CRC-64/XZ).

/// O número pelo qual o jogo conhece um recurso: o caminho em minúsculas, com `\`.
pub fn path_hash(path: &str) -> u64 {
    fnv1a(normal(path).as_bytes())
}

/// O caminho como o jogo o escreve.
pub fn normal(path: &str) -> String {
    path.trim().replace('/', "\\").to_ascii_lowercase()
}

pub fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01B3)
    })
}

const fn table() -> [u64; 256] {
    let mut all = [0; 256];
    let mut i = 0;
    while i < 256 {
        let (mut c, mut bit) = (i as u64, 0);
        while bit < 8 {
            c = if c & 1 == 1 {
                (c >> 1) ^ 0xC96C_5795_D787_0F42
            } else {
                c >> 1
            };
            bit += 1;
        }
        all[i] = c;
        i += 1;
    }
    all
}
static TABLE: [u64; 256] = table();

pub fn crc64(bytes: &[u8]) -> u64 {
    !bytes
        .iter()
        .fold(u64::MAX, |c, b| TABLE[usize::from(c as u8 ^ b)] ^ (c >> 8))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contas_conhecidas() {
        // Os vetores públicos de cada conta.
        assert_eq!(crc64(b"123456789"), 0x995D_C9BB_DF19_39FA);
        assert_eq!(fnv1a(b"a"), 0xAF63_DC4C_8601_EC8C);
        assert_eq!(path_hash("Base/A.mesh"), path_hash("base\\a.mesh"));
    }
}

//! A compressão do jogo. O programa não traz o Oodle: usa a DLL que já está na pasta do jogo de cada um. Escrever não
//! precisa dela: o jogo aceita um trecho guardado sem comprimir.

use std::path::Path;

use anyhow::{Result, bail, ensure};

pub const MAGIC: &[u8; 4] = b"KARK";

/// `OodleLZ_Decompress`.
type Decompress = unsafe extern "system" fn(
    *const u8,
    isize,
    *mut u8,
    isize,
    i32,
    i32,
    i32,
    *mut u8,
    isize,
    usize,
    usize,
    *mut u8,
    isize,
    i32,
) -> isize;

#[derive(Clone, Copy)]
pub struct Kraken(Decompress);

impl Kraken {
    /// `game` = a pasta do jogo.
    #[cfg(windows)]
    pub fn load(game: &Path) -> Result<Self> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
        let path = game.join("bin/x64/oo2ext_7_win64.dll");
        ensure!(path.is_file(), "não achei {}", path.display());
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: caminho terminado em zero; a DLL fica carregada até o programa acabar, então a função continua válida.
        let found = unsafe {
            let dll = LoadLibraryW(wide.as_ptr());
            ensure!(!dll.is_null(), "o Windows não abriu {}", path.display());
            GetProcAddress(dll, c"OodleLZ_Decompress".as_ptr().cast())
        };
        let Some(found) = found else {
            bail!("a DLL não tem OodleLZ_Decompress");
        };
        // SAFETY: é a assinatura pública dessa função.
        Ok(Kraken(unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, Decompress>(found)
        }))
    }

    #[cfg(not(windows))]
    pub fn load(_game: &Path) -> Result<Self> {
        bail!("a descompressão usa a DLL do jogo, que é do Windows")
    }

    /// Um trecho guardado; quem não começa com a marca já está pronto.
    pub fn open(&self, packed: &[u8]) -> Result<Vec<u8>> {
        if !packed.starts_with(MAGIC) || packed.len() < 8 {
            return Ok(packed.to_vec());
        }
        let size = u32::from_le_bytes(packed[4..8].try_into()?) as usize;
        ensure!(size < 1 << 30, "tamanho absurdo: {size}");
        let (body, mut out) = (&packed[8..], vec![0; size]);
        // SAFETY: os tamanhos são os dos dois vetores; fuzzSafe = 1 e sem memória de trabalho própria.
        let wrote = unsafe {
            (self.0)(
                body.as_ptr(),
                body.len() as isize,
                out.as_mut_ptr(),
                size as isize,
                1,
                0,
                0,
                std::ptr::null_mut(),
                0,
                0,
                0,
                std::ptr::null_mut(),
                0,
                3,
            )
        };
        ensure!(
            wrote == size as isize,
            "trecho comprimido estragado ({wrote} de {size})"
        );
        Ok(out)
    }
}

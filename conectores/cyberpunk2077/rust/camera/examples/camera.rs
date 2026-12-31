//! Confere a câmera do Cyberpunk, só lendo.
//!
//! - `camera arquivo CAMINHO`: o executável no disco tem o código esperado?
//! - `camera jogo PID [segundos]`: o mesmo com o jogo aberto, e depois a câmera ao vivo.

#[cfg(windows)]
fn main() {
    if let Err(e) = tool::run() {
        eprintln!("erro: {e}");
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
mod tool {
    use core::ffi::c_void;
    use std::time::Duration;

    use mb_cyberpunk_camera::layout::{LAYOUTS, Source, hash, read, system, verify};
    use mb_cyberpunk_rtti::game::{Check, Game};
    use mb_cyberpunk_rtti::memory::Memory;
    use mb_cyberpunk_rtti::pe::PeImage;
    use mb_cyberpunk_rtti::rtti::Rtti;
    use mb_cyberpunk_rtti::version::VERSIONS;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn ReadProcessMemory(
            p: *mut c_void,
            at: *const c_void,
            to: *mut c_void,
            len: usize,
            done: *mut usize,
        ) -> i32;
        fn K32EnumProcessModules(
            p: *mut c_void,
            modules: *mut *mut c_void,
            bytes: u32,
            needed: *mut u32,
        ) -> i32;
    }

    #[derive(Clone, Copy)]
    struct Other(*mut c_void);

    impl Memory for Other {
        fn read(&self, addr: u64, buf: &mut [u8]) -> bool {
            let (at, mut done) = (std::ptr::without_provenance(addr as usize), 0);
            // SAFETY: `buf` é nosso e tem o tamanho informado; o Windows valida o endereço no outro processo.
            let ok = unsafe {
                ReadProcessMemory(self.0, at, buf.as_mut_ptr().cast(), buf.len(), &mut done)
            };
            ok != 0 && done == buf.len()
        }
    }

    /// O executável como o Windows o carregaria, no endereço preferido.
    struct File(PeImage);

    impl Memory for File {
        fn read(&self, addr: u64, buf: &mut [u8]) -> bool {
            let from = self
                .0
                .to_rva(addr)
                .and_then(|r| self.0.bytes.get(r as usize..)?.get(..buf.len()));
            from.map(|b| buf.copy_from_slice(b)).is_some()
        }
    }

    pub fn run() -> Result<(), String> {
        let args: Vec<String> = std::env::args().skip(1).collect();
        match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            ["arquivo", path] => file(path),
            ["jogo", pid] => game(pid, "10"),
            ["jogo", pid, seconds] => game(pid, seconds),
            _ => Err("uso: camera arquivo CAMINHO | camera jogo PID [segundos]".into()),
        }
    }

    fn file(path: &str) -> Result<(), String> {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let image = PeImage::parse(&bytes).map_err(|e| e.to_string())?;
        let codes = LAYOUTS
            .iter()
            .flat_map(|l| [l.build, l.make, l.tick, l.foliage]);
        let codes: Vec<_> = codes.collect();
        // O Windows reescreve estes endereços ao carregar: um deles dentro do código mudaria o SHA-256.
        let moved = relocations(&image).ok_or("tabela de relocações inválida")?;
        println!("{} relocações", moved.len());
        let base = image.base;
        let memory = File(image);
        for c in &codes {
            let inside = moved
                .iter()
                .filter(|r| (c.rva..c.rva + c.len).contains(r))
                .count();
            println!(
                "{:#x} {} {inside} relocações: {:?}",
                c.rva,
                c.name,
                hash(&memory, base, c)
            );
        }
        println!("confere: {}", verify(&memory, base)?.name);
        Ok(())
    }

    fn relocations(image: &PeImage) -> Option<Vec<u32>> {
        let directory = image.u32(0x3C)? + 24 + 112 + 5 * 8;
        let (mut at, size) = (image.u32(directory)?, image.u32(directory + 4)?);
        let end = at + size;
        let mut all = Vec::new();
        while at < end {
            let (page, len) = (image.u32(at)?, image.u32(at + 4)?);
            if len < 8 {
                return None;
            }
            for entry in image
                .bytes
                .get(at as usize + 8..(at + len) as usize)?
                .as_chunks::<2>()
                .0
            {
                let entry = u16::from_le_bytes(*entry);
                if entry >> 12 != 0 {
                    all.push(page + u32::from(entry & 0xFFF));
                }
            }
            at += len;
        }
        Some(all)
    }

    fn game(pid: &str, seconds: &str) -> Result<(), String> {
        let pid = pid.parse().map_err(|_| "PID inválido")?;
        let seconds: u32 = seconds.parse().map_err(|_| "segundos inválidos")?;
        // SAFETY: só pede consulta e leitura (0x410); o primeiro módulo é o executável.
        let (process, base) = unsafe {
            let p = OpenProcess(0x410, 0, pid);
            let (mut module, mut needed) = (std::ptr::null_mut(), 0);
            if p.is_null() || K32EnumProcessModules(p, &mut module, 8, &mut needed) == 0 {
                return Err(std::io::Error::last_os_error().to_string());
            }
            (Other(p), module.addr() as u64)
        };
        // Com o VR ligado o código tem o nosso gancho e não confere: a leitura segue assim mesmo.
        let layout = verify(&process, base).unwrap_or_else(|e| {
            println!("aviso: {e}");
            &LAYOUTS[0]
        });
        println!("código da câmera: {}", layout.name);
        let rtti =
            Rtti::open(process, base, &VERSIONS[0])?.ok_or("sistema de tipos não iniciado")?;
        let mut game = Game::new(rtti, &VERSIONS[0]);
        match game.check() {
            Check::Ready => {}
            Check::Waiting(w) => return Err(format!("o jogo ainda está abrindo: {w}")),
            Check::Mismatch(w) => return Err(format!("não bate: {w}")),
        }
        let this = game
            .camera_system()
            .ok_or("sem sistema de câmeras: carregue um save")?;
        for _ in 0..seconds * 4 {
            match read(&process, base, layout, this) {
                None => println!("sem leitura"),
                Some(r) => {
                    let p = r.data.position;
                    // A imagem e o jogo não são lidos no mesmo instante: andando, uma diferença pequena é normal.
                    let apart = [0, 1, 2].map(|i| r.image[i].wrapping_sub(p[i]) as f32 / 131_072.0);
                    let who = match r.source {
                        Source::Player => "jogador",
                        Source::Game => "jogo (cena)",
                        Source::Special => "especial",
                    };
                    let turn: Option<Vec<f32>> = (0..4)
                        .map(|i| process.f32(this + system::IMAGE as u64 + 0x10 + i * 4))
                        .collect();
                    println!(
                        "{who:12} câmera {:#x} fov {:.1} posição {:.2?} imagem-jogo {apart:.3?} m, rotação {:.3?} imagem {turn:.3?}",
                        r.camera,
                        r.data.fov,
                        p.map(|v| v as f32 / 131_072.0),
                        r.data.rotation,
                    );
                }
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        Ok(())
    }
}

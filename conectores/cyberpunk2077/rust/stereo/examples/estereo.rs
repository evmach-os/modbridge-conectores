//! Confere o modo de dois olhos do Cyberpunk, só lendo.
//!
//! - `estereo arquivo CAMINHO`: o executável no disco tem o código esperado?
//! - `estereo jogo PID [segundos]`: o mesmo com o jogo aberto; depois o monitor, a câmera e o que vai ao Streamline.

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

    use mb_cyberpunk_rtti::game::{Check, Game};
    use mb_cyberpunk_rtti::memory::Memory;
    use mb_cyberpunk_rtti::pe::PeImage;
    use mb_cyberpunk_rtti::rtti::Rtti;
    use mb_cyberpunk_rtti::version::VERSIONS;
    use mb_cyberpunk_stereo::eyes::{camera, metres};
    use mb_cyberpunk_stereo::layout::{LAYOUTS, Layout, WIDE, hash, monitor, verify, verify_wide};

    /// A câmera de imagem dentro do `CameraSystem`.
    const IMAGE: u64 = 0x60;
    /// Na plataforma: o que o jogo guarda para o DLSS, e nele a cópia do que vai em `slSetConstants`.
    const PLATFORM_DLSS: u64 = 0x4658;
    const CONSTANTS: u64 = 0x200;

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
            _ => Err("uso: estereo arquivo CAMINHO | estereo jogo PID [segundos]".into()),
        }
    }

    fn file(path: &str) -> Result<(), String> {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let image = PeImage::parse(&bytes).map_err(|e| e.to_string())?;
        // O Windows reescreve estes endereços ao carregar: um deles dentro do código mudaria o SHA-256.
        let moved = relocations(&image).ok_or("tabela de relocações inválida")?;
        let base = image.base;
        let memory = File(image);
        let wide = WIDE.iter().flat_map(|w| [&w.camera, &w.plane]);
        for c in LAYOUTS.iter().flat_map(Layout::codes).chain(wide) {
            let found = hash(&memory, base, c).unwrap_or_default();
            let inside = moved
                .iter()
                .filter(|r| (c.rva..c.rva + c.len).contains(r))
                .count();
            println!("{:#x} {found} {inside} relocações: {}", c.rva, c.name);
        }
        println!("confere: {}", verify(&memory, base)?.name);
        verify_wide(&memory, base)?;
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
        // Com os ganchos no lugar o código não confere: a leitura segue assim mesmo.
        let layout = verify(&process, base).unwrap_or_else(|e| {
            println!("aviso: {e}");
            &LAYOUTS[0]
        });
        let rtti =
            Rtti::open(process, base, &VERSIONS[0])?.ok_or("sistema de tipos não iniciado")?;
        let mut game = Game::new(rtti, &VERSIONS[0]);
        let system = match game.check() {
            Check::Ready => game.camera_system(),
            _ => None,
        };
        for _ in 0..seconds {
            screen(&process, base, layout);
            match system {
                Some(at) => image(&process, at + IMAGE),
                None => println!("  câmera: carregue um save"),
            }
            streamline(&process, base, layout);
            std::thread::sleep(Duration::from_secs(1));
        }
        Ok(())
    }

    fn screen(p: &Other, base: u64, l: &Layout) {
        let switch = |rva: u32| p.u8(base + u64::from(rva));
        let Some(at) = l.existing_monitor(p, base) else {
            return println!("monitor: ausente");
        };
        println!(
            "monitor {at:#x}: carregado {:?}, objeto {:x?}, grade {:?}x{:?}; interruptores: usar {:?}, dois olhos {:?}, lado a lado {:?}",
            p.u8(at),
            p.u64(at + monitor::INTERFACE as u64),
            p.u32(at + monitor::GRID_WIDTH as u64),
            p.u32(at + monitor::GRID_HEIGHT as u64),
            switch(l.switch_override),
            switch(l.switch_stereo),
            switch(l.switch_side_by_side),
        );
    }

    fn image(p: &Other, at: u64) {
        one(p, "meio", at);
        for (name, field) in [("esquerda", camera::LEFT), ("direita", camera::RIGHT)] {
            if let Some(eye) = p.ptr(at + field as u64) {
                one(p, name, eye);
            }
        }
    }

    fn one(p: &Other, name: &str, at: u64) {
        let f = |field: usize| p.f32(at + field as u64).unwrap_or(f32::NAN);
        let position = [0, 4, 8].map(|i| {
            p.u32(at + i)
                .map_or(f32::NAN, |v| v as i32 as f32 / 131_072.0)
        });
        println!(
            "  {name:8} marcas {:?} olho {:?} posição {position:.3?} fov {:.1} aspecto {:.3} desloc ({:.4}, {:.4}) distância {:.4} convergência {:.1}",
            p.u8(at + camera::FLAGS as u64),
            p.u8(at + camera::EYE as u64),
            f(camera::FOV),
            f(camera::ASPECT),
            f(camera::SHIFT_X),
            f(camera::SHIFT_Y),
            f(camera::SEPARATION),
            f(camera::CONVERGENCE),
        );
    }

    /// Responde se a profundidade é invertida e quais são os planos, sem entrar no jogo.
    fn streamline(p: &Other, base: u64, l: &Layout) {
        let Some(at) = p
            .ptr(base + u64::from(l.platform))
            .and_then(|platform| p.ptr(platform + PLATFORM_DLSS))
        else {
            return println!("  DLSS: ausente");
        };
        let c = at + CONSTANTS;
        let f = |field: u64| p.f32(c + field).unwrap_or(f32::NAN);
        let mut m = [[0f32; 4]; 4];
        for (i, v) in m.iter_mut().flatten().enumerate() {
            *v = f(0x20 + 4 * i as u64);
        }
        println!(
            "  DLSS: desenho {:?}x{:?} saída {:?}x{:?}; perto {} longe {} fov {:.2} invertida {:?} escala dos vetores ({}, {})",
            p.u32(at + 0x3D0),
            p.u32(at + 0x3D4),
            p.u32(at + 0x3E0),
            p.u32(at + 0x3E4),
            f(0x1A8),
            f(0x1AC),
            f(0x1B0),
            p.u8(c + 0x1BC),
            f(0x168),
            f(0x16C),
        );
        println!("  projeção {m:.4?}");
        let table = [0.01, 0.1, 0.5, 0.9, 0.99].map(|d| (d, metres(&m, d)));
        println!("  profundidade -> metros: {table:.3?}");
    }
}

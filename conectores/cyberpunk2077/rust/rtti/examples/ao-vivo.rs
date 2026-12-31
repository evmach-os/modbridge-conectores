//! Lê o Cyberpunk aberto, de fora dele e só para leitura: confere os formatos sem reabrir o jogo a cada tentativa.
//! Uso: `ao-vivo PID [segundos] [pasta do despejo de tipos]`.

#[cfg(windows)]
fn main() {
    if let Err(e) = live::run() {
        eprintln!("erro: {e}");
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
mod live {
    use core::ffi::c_void;
    use std::time::{Duration, Instant};

    use mb_cyberpunk_rtti::game::{Check, Game};
    use mb_cyberpunk_rtti::memory::Memory;
    use mb_cyberpunk_rtti::rtti::Rtti;
    use mb_cyberpunk_rtti::session::{Collector, check_loaded};
    use mb_cyberpunk_rtti::version::VERSIONS;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn ReadProcessMemory(
            process: *mut c_void,
            addr: *const c_void,
            buf: *mut c_void,
            len: usize,
            read: *mut usize,
        ) -> i32;
        fn K32EnumProcessModules(
            process: *mut c_void,
            modules: *mut *mut c_void,
            bytes: u32,
            needed: *mut u32,
        ) -> i32;
    }
    const PROCESS_VM_READ: u32 = 0x10;
    const PROCESS_QUERY_INFORMATION: u32 = 0x400;

    #[derive(Clone, Copy)]
    struct Other(*mut c_void);

    impl Memory for Other {
        fn read(&self, addr: u64, buf: &mut [u8]) -> bool {
            let mut done = 0;
            // SAFETY: `buf` é nosso e tem o tamanho informado; o Windows valida o endereço no outro processo.
            let ok = unsafe {
                ReadProcessMemory(
                    self.0,
                    std::ptr::without_provenance(addr as usize),
                    buf.as_mut_ptr().cast(),
                    buf.len(),
                    &mut done,
                )
            };
            ok != 0 && done == buf.len()
        }
    }

    pub fn run() -> Result<(), String> {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let pid = args
            .first()
            .and_then(|a| a.parse().ok())
            .ok_or("uso: ao-vivo PID [segundos] [pasta]")?;
        let seconds: u64 = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(3);
        // SAFETY: só pede leitura; o primeiro módulo listado é o executável.
        let (process, base) = unsafe {
            let p = OpenProcess(PROCESS_VM_READ | PROCESS_QUERY_INFORMATION, 0, pid);
            let (mut module, mut needed) = (std::ptr::null_mut(), 0);
            if p.is_null()
                || K32EnumProcessModules(
                    p,
                    &mut module,
                    size_of::<*mut c_void>() as u32,
                    &mut needed,
                ) == 0
            {
                return Err(std::io::Error::last_os_error().to_string());
            }
            (Other(p), module.addr() as u64)
        };
        let v = &VERSIONS[0];
        check_loaded(&process, base, v)?;
        let rtti = Rtti::open(process, base, v)?.ok_or("sistema de tipos não iniciado")?;
        println!("{} tipos", rtti.type_count());
        if let Some(dir) = args.get(2) {
            #[cfg(debug_assertions)]
            println!(
                "{:?}",
                mb_cyberpunk_rtti::dump::write(&rtti, std::path::Path::new(dir), v)
            );
            #[cfg(not(debug_assertions))]
            println!("despejo só em debug: {dir}");
        }
        let mut game = Game::new(rtti, v);
        match game.check() {
            Check::Ready => println!("conferência: tudo certo"),
            Check::Waiting(w) => return Err(format!("esperando: {w}")),
            Check::Mismatch(w) => return Err(format!("não bate: {w}")),
        }
        let mut collector = Collector::default();
        let end = Instant::now() + Duration::from_secs(seconds);
        while Instant::now() < end {
            let t = Instant::now();
            let all = collector.collect(&game);
            let took = t.elapsed();
            match all.split_first() {
                None => println!("sem jogador: {}", game.diagnose()),
                Some((p, npcs)) => {
                    println!(
                        "{:.2} ms, {} NPCs\n  {p:?}",
                        took.as_secs_f64() * 1000.0,
                        npcs.len()
                    );
                    for n in npcs.iter().take(3) {
                        println!("  npc {n:?}");
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        Ok(())
    }
}

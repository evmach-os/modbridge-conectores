//! Um "jogo" de mentira: um bloco de memória com as mesmas funções, tabela e campos, e o gancho de verdade por cima.
#![cfg(all(windows, target_arch = "x86_64"))]

use std::ffi::c_void;
use std::sync::atomic::{
    AtomicBool,
    Ordering::{Relaxed, SeqCst},
};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use mb_cyberpunk_camera::hook::install;
use mb_cyberpunk_camera::layout::{self, BUILD_SLOT, Code, LAYOUTS, Layout, Source, system};
use mb_cyberpunk_camera::{rest, set_riding, summary, turn_off, turn_on};
use mb_cyberpunk_rtti::memory::ProcessMemory;
use mb_vr::fake::FakeRuntime;
use mb_vr::hands::WORLD;
use mb_vr::head::{HeadTracker, SLOT};
use mb_vr::math::{Pose, Quat, Vec3};
use mb_vr::runtime::SessionState;
use mb_vr::{SessionConfig, VrSession};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualAlloc(at: *const c_void, len: usize, kind: u32, protection: u32) -> *mut c_void;
}

const BUILD: u32 = 0x1000;
const MAKE: u32 = 0x1100;
const TICK: u32 = 0x1200;
const FOLIAGE: u32 = 0x1300;
const AIM: u32 = 0x1400;
const VT_SYSTEM: u32 = 0x2000;
const VT_FPP: u32 = 0x3000;
const VT_VEHICLE: u32 = 0x3100;
const VT_BLEND: u32 = 0x3180;
const VT_SCENE: u32 = 0x3200;

/// O gancho é um só por processo: um teste de cada vez.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    let g = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    turn_off().unwrap();
    SLOT.publish(None);
    g
}

extern "system" fn make(_: *mut c_void, out: *mut u8, data: *const u8) -> *mut u8 {
    assert_eq!(data.addr() % 16, 0);
    // SAFETY: o teste passa 0x90 bytes dos dois lados.
    unsafe { std::ptr::copy_nonoverlapping(data, out, 0x90) };
    out
}

struct Game {
    base: u64,
    layout: &'static Layout,
    system: Vec<u64>,
    component: Vec<u64>,
    _stack: Box<[u64; 4]>,
    alive: Box<u32>,
}

impl Game {
    fn new() -> Self {
        // SAFETY: bloco novo, com permissão para tudo; o processo de teste nunca o libera.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 0x4000, 0x3000, 0x40) }.addr() as u64;
        assert_ne!(base, 0);
        let put = |rva: u32, bytes: &[u8]| {
            let to = std::ptr::with_exposed_provenance_mut::<u8>((base + u64::from(rva)) as usize);
            // SAFETY: dentro do bloco.
            unsafe { to.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
        };
        put(BUILD, &[0xCC; 0x800]);
        // mov [rsp+8],rbx / lea r8,[rcx+500h] / mov rbx,[rsp+8] / jmp MAKE
        let mut code = vec![
            0x48, 0x89, 0x5C, 0x24, 8, 0x4C, 0x8D, 0x81, 0, 5, 0, 0, 0x48, 0x8B, 0x5C, 0x24, 8,
            0xE9,
        ];
        code.extend((MAKE - BUILD - 22).to_le_bytes());
        put(BUILD, &code);
        // mov rax, make / jmp rax
        let mut code = vec![0x48, 0xB8];
        code.extend((make as *const () as u64).to_le_bytes());
        code.extend([0xFF, 0xE0]);
        put(MAKE, &code);
        // sub rsp,28h / call BUILD / add rsp,28h / ret
        for at in [TICK, AIM] {
            let mut code = vec![0x48, 0x83, 0xEC, 0x28, 0xE8];
            code.extend(BUILD.wrapping_sub(at + 9).to_le_bytes());
            code.extend([0x48, 0x83, 0xC4, 0x28, 0xC3]);
            put(at, &code);
        }
        // sub rsp,28h / mov rax,[rcx] / call [rax+2E8h] / add rsp,28h / ret
        let mut code = vec![0x48, 0x83, 0xEC, 0x28, 0x48, 0x8B, 1, 0xFF, 0x90];
        code.extend(BUILD_SLOT.to_le_bytes());
        code.extend([0x48, 0x83, 0xC4, 0x28, 0xC3]);
        put(FOLIAGE, &code);
        put(
            VT_SYSTEM + BUILD_SLOT,
            &(base + u64::from(BUILD)).to_le_bytes(),
        );

        let code = |rva, len| {
            let mut c = Code {
                name: "teste",
                rva,
                len,
                sha256: "",
            };
            c.sha256 = Box::leak(
                layout::hash(&ProcessMemory, base, &c)
                    .unwrap()
                    .into_boxed_str(),
            );
            c
        };
        let layout = Box::leak(Box::new(Layout {
            name: "teste",
            timestamp: 0,
            build: code(BUILD, 22),
            make: code(MAKE, 12),
            tick: code(TICK, 14),
            foliage: code(FOLIAGE, 18),
            tick_return: TICK + 9,
            foliage_return: FOLIAGE + 13,
            vt_camera_system: VT_SYSTEM,
            vt_fpp: VT_FPP,
            vt_vehicle: VT_VEHICLE,
            vt_vehicle_blend: VT_BLEND,
        }));
        let component = vec![0u64; 0x400 / 8];
        let stack = Box::new([component.as_ptr() as u64, 0, 0, 0]);
        let mut g = Self {
            base,
            layout,
            system: vec![0; 0x600 / 8],
            component,
            alive: Box::new(1),
            _stack: stack,
        };
        g.system[0] = base + u64::from(VT_SYSTEM);
        g.system[system::STACK / 8] = g._stack.as_ptr() as u64;
        g.system[system::STACK_LEN / 8] = 1 << 32; // +0x54 é a metade de cima
        g.system[system::DATA / 8 + 3] = u64::from(1f32.to_bits()) << 32; // rotação: w = 1
        g.camera(VT_FPP, false);
        g
    }

    /// Troca a câmera que manda.
    fn camera(&mut self, table: u32, locked: bool) {
        self.component[0] = self.base + u64::from(table);
        let at = layout::HEADING_LOCKED as usize;
        self.component[at / 8] = u64::from(locked) << (at % 8 * 8);
    }

    fn on(&self) -> Result<(), String> {
        // SAFETY: o jogo falso nunca é liberado e tem as assinaturas certas.
        unsafe {
            install(
                self.base,
                layout::check(&ProcessMemory, self.base, self.layout).map(|()| self.layout),
            )
        }
    }

    /// Chama a função do jogo em `rva` e devolve posição (em metros) e rotação da imagem.
    fn call(&self, rva: u32) -> ([f32; 3], [f32; 4]) {
        let mut out = [0u64; 0x90 / 8];
        // SAFETY: função montada em `new`, com esta assinatura.
        let f: extern "system" fn(*const u64, *mut u64) -> *mut u64 =
            unsafe { std::mem::transmute((self.base + u64::from(rva)) as usize) };
        assert_eq!(f(self.system.as_ptr(), out.as_mut_ptr()), out.as_mut_ptr());
        let word = |i: usize| (out[i / 2] >> (i % 2 * 32)) as u32;
        (
            [0, 1, 2].map(|i| word(i) as i32 as f32 / 131_072.0),
            [4, 5, 6, 7].map(|i| f32::from_bits(word(i))),
        )
    }

    /// Vários quadros, até a entrada suave acabar.
    fn settle(&self, head: Option<Pose>) -> ([f32; 3], [f32; 4]) {
        for _ in 0..40 {
            SLOT.publish(head);
            self.call(TICK);
            std::thread::sleep(Duration::from_millis(12));
        }
        SLOT.publish(head);
        self.call(TICK)
    }

    fn code(&self) -> String {
        layout::hash(&ProcessMemory, self.base, &self.layout.build).unwrap()
    }
}

const STILL: ([f32; 3], [f32; 4]) = ([0.0; 3], [0.0, 0.0, 0.0, 1.0]);

fn leaning() -> Pose {
    Pose::new(Vec3::new(0.25, 0.0, -0.5), Quat::from_yaw(0.6))
}

fn near(a: &[f32], b: &[f32]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)
}

#[test]
fn a_imagem_segue_a_cabeca_e_a_mira_nao() {
    let _g = alone();
    let game = Game::new();
    let before = game.system.clone();
    game.on().unwrap();
    let (p, q) = game.settle(Some(leaning()));
    assert!(
        near(&p, &[0.25, 0.5, 0.0]) && near(&q, &[0.0, 0.0, 0.3f32.sin(), 0.3f32.cos()]),
        "{p:?} {q:?}"
    );
    assert!(near(&game.call(FOLIAGE).0, &p));
    assert_eq!(game.call(AIM), STILL);
    assert_eq!(game.system, before, "o sistema do jogo não pode mudar");
    assert!(
        summary().contains(" 0 sem leitura, 0 de outra câmera (a última: 0x0), 0 falhas"),
        "{}",
        summary()
    );
    // Headset parado: volta sozinha.
    assert_eq!(game.settle(None), STILL);
    turn_off().unwrap();
}

#[test]
fn num_menu_a_camera_descansa_e_volta_sem_transicao() {
    let _g = alone();
    let game = Game::new();
    game.on().unwrap();
    let moved = game.settle(Some(leaning()));
    assert!(WORLD.read().is_some());
    rest(true, "menu");
    assert!(WORLD.read().is_none());
    SLOT.publish(Some(leaning()));
    assert_eq!((game.call(TICK), game.call(FOLIAGE)), (STILL, STILL));
    assert!(WORLD.read().is_none());
    rest(false, "");
    SLOT.publish(Some(leaning()));
    let back = game.call(TICK);
    assert!(near(&back.0, &moved.0) && near(&back.1, &moved.1));
    assert!(WORLD.read().is_some());
    turn_off().unwrap();
}

static RIDING: AtomicBool = AtomicBool::new(false);

#[test]
fn cenas_guardam_a_rotacao_do_jogo() {
    let _g = alone();
    set_riding(|| RIDING.load(Relaxed));
    let mut game = Game::new();
    game.on().unwrap();
    for (table, locked, free) in [
        (VT_SCENE, false, false),
        (VT_FPP, true, false),
        (VT_VEHICLE, false, true),
        (VT_BLEND, false, true),
    ] {
        game.camera(table, locked);
        let (p, q) = game.settle(Some(leaning()));
        assert!(near(&p, &[0.25, 0.5, 0.0]), "{p:?}");
        assert_eq!(near(&q, &STILL.1), !free, "{table:#x} {q:?}");
    }
    // Dirigindo, o jogo prende o olhar ao carro, mas a cabeça continua livre. Numa cena, não.
    RIDING.store(true, Relaxed);
    for (table, free) in [(VT_FPP, true), (VT_SCENE, false)] {
        game.camera(table, true);
        let (_, q) = game.settle(Some(leaning()));
        assert_eq!(near(&q, &STILL.1), !free, "no veículo, {table:#x} {q:?}");
    }
    RIDING.store(false, Relaxed);
    game.camera(VT_VEHICLE, false);
    // Câmera especial viva: nada muda. Morta: volta a seguir.
    game.system[system::OVERRIDE / 8] = game.component.as_ptr() as u64;
    game.system[system::OVERRIDE_COUNT / 8] = std::ptr::from_ref(&*game.alive) as u64;
    assert_eq!(game.settle(Some(leaning())), STILL);
    assert_eq!(game.call(FOLIAGE), STILL);
    *game.alive = 0;
    assert_ne!(game.settle(Some(leaning())), STILL);
    turn_off().unwrap();
}

#[test]
fn objeto_estranho_ou_ponteiro_ruim_deixa_o_jogo_como_esta() {
    let _g = alone();
    let mut game = Game::new();
    game.on().unwrap();
    let good = game.system.clone();
    for (field, value) in [
        (0, game.base + u64::from(VT_FPP)),
        (system::STACK / 8, 0xDEAD_0000),
        (system::STACK_LEN / 8, u64::MAX),
        (system::STACK_LEN / 8, 0),
        (system::OVERRIDE_COUNT / 8, 0xDEAD_0000),
    ] {
        game.system.clone_from(&good);
        game.system[system::OVERRIDE / 8] = 1;
        game.system[field] = value;
        assert_eq!(game.settle(Some(leaning())), STILL, "{field} {value:#x}");
    }
    turn_off().unwrap();
}

#[test]
fn liga_e_desliga_com_o_jogo_rodando() {
    let _g = alone();
    let game = Game::new();
    let clean = game.code();
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        for rva in [TICK, FOLIAGE, AIM] {
            let (game, stop) = (&game, &stop);
            s.spawn(move || {
                while !stop.load(SeqCst) {
                    let (p, _) = game.call(rva);
                    assert!(p.iter().all(|v| v.abs() < 1.0) && (rva != AIM || p == [0.0; 3]));
                }
            });
        }
        for _ in 0..100 {
            SLOT.publish(Some(leaning()));
            game.on().unwrap();
            game.on().unwrap();
            assert_ne!(game.code(), clean);
            turn_off().unwrap();
            turn_off().unwrap();
            assert_eq!(game.code(), clean);
        }
        stop.store(true, SeqCst);
    });
    assert_eq!(game.call(TICK), STILL);
}

#[test]
fn codigo_diferente_nao_liga() {
    let _g = alone();
    for rva in [
        BUILD + 6,
        MAKE + 3,
        TICK + 1,
        FOLIAGE + 1,
        VT_SYSTEM + BUILD_SLOT,
    ] {
        let game = Game::new();
        let at = std::ptr::with_exposed_provenance_mut::<u8>((game.base + u64::from(rva)) as usize);
        // SAFETY: byte do bloco deste jogo falso, que ninguém está executando.
        unsafe { *at ^= 1 };
        let (code, error) = (game.code(), game.on().unwrap_err());
        assert!(error.contains("esperad"), "{error}");
        assert_eq!(game.code(), code);
    }
    // Este processo não é o jogo.
    assert!(turn_on().unwrap_err().contains("versão desconhecida"));
}

#[test]
fn do_headset_falso_ate_a_imagem() {
    let _g = alone();
    let game = Game::new();
    game.on().unwrap();
    let mut fake = FakeRuntime::default();
    let mut vr = VrSession::open(&mut fake, SessionConfig::default()).unwrap();
    for s in [
        SessionState::Ready,
        SessionState::Synchronized,
        SessionState::Visible,
        SessionState::Focused,
    ] {
        fake.push_state(s);
    }
    let mut tracker = HeadTracker::new(&SLOT);
    let mut run = |vr: &mut VrSession, head: Pose| {
        fake.state().head = Some(head);
        for _ in 0..40 {
            let f = vr.begin_frame().unwrap().unwrap();
            tracker.update(vr, &f);
            vr.end_frame(&[]).unwrap();
            game.call(TICK);
            std::thread::sleep(Duration::from_millis(12));
        }
        game.call(TICK)
    };
    // De lado na sala: recentralizar faz dali a posição neutra.
    let seat = Pose::new(Vec3::new(1.0, 1.2, 0.5), Quat::from_yaw(1.1));
    run(&mut vr, seat);
    vr.recenter();
    let (p, q) = run(&mut vr, seat);
    assert!(near(&p, &STILL.0) && near(&q, &STILL.1), "{p:?} {q:?}");
    // Meio palmo à frente de onde o usuário olha é +Y no jogo.
    let forward = seat * Pose::new(Vec3::new(0.0, 0.0, -0.1), Quat::IDENTITY);
    let (p, _) = run(&mut vr, forward);
    assert!(near(&p, &[0.0, 0.1, 0.0]), "{p:?}");
    turn_off().unwrap();
}

#[test]
fn a_tabela_de_versoes_esta_preenchida() {
    for l in LAYOUTS {
        for c in [l.build, l.make, l.tick, l.foliage] {
            assert_eq!(c.sha256.len(), 64, "{}", c.name);
        }
        assert!((l.tick.rva..l.tick.rva + l.tick.len).contains(&l.tick_return));
        assert!((l.foliage.rva..l.foliage.rva + l.foliage.len).contains(&l.foliage_return));
    }
    assert_ne!(Source::Player, Source::Game);
}

//! Um "jogo" de mentira com as mesmas funções, tabelas e campos, e os ganchos de verdade por cima.
#![cfg(all(windows, target_arch = "x86_64"))]

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{Mutex, MutexGuard, PoisonError};

use mb_cyberpunk_rtti::memory::ProcessMemory;
use mb_cyberpunk_stereo::eyes::camera;
use mb_cyberpunk_stereo::hook::prepare_in;
use mb_cyberpunk_stereo::layout::{self, Code, Layout, PLATFORM_MONITOR, monitor};
use mb_cyberpunk_stereo::{
    Eyes, drawing_both, pause, prepare, ready, set_eyes, summary, turn_off, turn_on,
};
use mb_vr::math::{Fov, Pose, Quat, Vec3};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualAlloc(at: *const c_void, len: usize, kind: u32, protection: u32) -> *mut c_void;
}

const MONITOR: u32 = 0x1000;
const GRID: u32 = 0x1100;
const SEPARATION: u32 = 0x1200;
const WEAPON: u32 = 0x1300;
const MATRICES: u32 = 0x1400;
const TABLE: u32 = 0x2000;
const PLATFORM: u32 = 0x2100;
const SWITCHES: u32 = 0x2200;

/// Os ganchos são um conjunto só por processo: um teste de cada vez.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    let g = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    turn_off().unwrap();
    g
}

static FILLED: AtomicU64 = AtomicU64::new(0);

extern "system" fn construct(this: *mut u8) -> *mut u8 {
    // SAFETY: o teste passa um objeto do tamanho certo.
    unsafe { this.write_bytes(0, monitor::SIZE) };
    this
}
extern "system" fn fill(at: *mut u8, count: usize, value: *const f32) -> usize {
    // SAFETY: chamado pelo desvio com um número.
    assert_eq!(unsafe { *value }, f32::MAX);
    assert!(!at.is_null());
    FILLED.store(count as u64, SeqCst);
    0
}
extern "system" fn separation(_: *mut c_void) -> f32 {
    0.02
}
extern "system" fn weapon(_: *mut c_void) -> f32 {
    0.01
}

type Camera = [u32; camera::SIZE / 4];

fn get(c: &Camera, at: usize) -> f32 {
    f32::from_bits(c[at / 4])
}

/// As contas de 0x5E3A90, no que interessa: escala, convergência e deslocamento.
extern "system" fn matrices(c: *mut Camera) -> usize {
    // SAFETY: o teste passa uma câmera inteira.
    let c = unsafe { &mut *c };
    let y = get(c, camera::ZOOM) / (get(c, camera::FOV).to_radians() / 2.0).tan();
    let x = y / get(c, camera::ASPECT);
    let side = match c[camera::EYE / 4] & 0xFF {
        1 => 0.5,
        2 => -0.5,
        _ => 0.0,
    };
    let off = side * get(c, camera::SEPARATION) * x / get(c, camera::CONVERGENCE).max(0.1);
    for (at, v) in [
        (0, x),
        (0x14, y),
        (0x20, off + get(c, camera::SHIFT_X)),
        (0x24, get(c, camera::SHIFT_Y)),
    ] {
        c[(camera::PROJECTION + at) / 4] = v.to_bits();
    }
    7
}

struct Game {
    base: u64,
    layout: &'static Layout,
    platform: Vec<u64>,
    object: Vec<u64>,
}

/// Uma câmera pronta: x, y, deslocamento em x e em y.
type Projection = [f32; 4];

impl Game {
    fn new() -> Self {
        // SAFETY: bloco novo, com permissão para tudo; o processo de teste nunca o libera.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 0x3000, 0x3000, 0x40) }.addr() as u64;
        assert_ne!(base, 0);
        let put = |rva: u32, bytes: &[u8]| {
            let to = std::ptr::with_exposed_provenance_mut::<u8>((base + u64::from(rva)) as usize);
            // SAFETY: dentro do bloco.
            unsafe { to.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
        };
        put(MONITOR, &[0xCC; 0x800]);
        for (rva, f) in [
            (MONITOR, construct as *const () as u64),
            (GRID, fill as *const () as u64),
            (SEPARATION, separation as *const () as u64),
            (WEAPON, weapon as *const () as u64),
            (MATRICES, matrices as *const () as u64),
        ] {
            // mov rax, f / jmp rax
            let mut code = vec![0x48, 0xB8];
            code.extend(f.to_le_bytes());
            code.extend([0xFF, 0xE0]);
            put(rva, &code);
        }
        put(TABLE, &(base + u64::from(SEPARATION)).to_le_bytes());
        put(TABLE + 8, &(base + u64::from(WEAPON)).to_le_bytes());
        let code = |rva| {
            let mut c = Code {
                name: "teste",
                rva,
                len: 12,
                sha256: "",
            };
            c.sha256 = layout::hash(&ProcessMemory, base, &c).unwrap().leak();
            c
        };
        let layout = Box::leak(Box::new(Layout {
            name: "teste",
            timestamp: 0,
            monitor: code(MONITOR),
            grid: code(GRID),
            separation: code(SEPARATION),
            weapon_separation: code(WEAPON),
            matrices: code(MATRICES),
            checked: &[],
            platform_table: TABLE,
            platform: PLATFORM,
            switch_override: SWITCHES,
            switch_stereo: SWITCHES + 1,
            switch_side_by_side: SWITCHES + 2,
        }));
        Self {
            base,
            layout,
            platform: vec![0; PLATFORM_MONITOR as usize / 8 + 1],
            object: vec![0; monitor::SIZE / 8],
        }
    }

    fn at<T: Copy>(&self, rva: u32) -> T {
        // SAFETY: dentro do bloco, com o tipo que o teste gravou.
        unsafe {
            std::ptr::with_exposed_provenance::<T>((self.base + u64::from(rva)) as usize)
                .read_volatile()
        }
    }

    fn prepare(&self) -> Result<(), String> {
        // SAFETY: o jogo falso nunca é liberado e tem as assinaturas certas.
        unsafe {
            prepare_in(
                self.base,
                layout::check(&ProcessMemory, self.base, self.layout).map(|()| self.layout),
            )
        }
    }

    /// O jogo cria o vídeo: constrói o monitor, guarda na plataforma e o abre.
    fn start(&mut self) {
        let this = self.object.as_mut_ptr();
        // SAFETY: função montada em `new`.
        let f: extern "system" fn(*mut u64) -> *mut u64 =
            unsafe { std::mem::transmute((self.base + u64::from(MONITOR)) as usize) };
        assert_eq!(f(this), this);
        self.platform[PLATFORM_MONITOR as usize / 8] = this.expose_provenance() as u64;
        let at = std::ptr::with_exposed_provenance_mut::<u64>(
            (self.base + u64::from(PLATFORM)) as usize,
        );
        // SAFETY: dentro do bloco.
        unsafe { at.write_volatile(self.platform.as_ptr().expose_provenance() as u64) };
        if self.object[0] as u8 == 0 {
            return;
        }
        let factory = self.object[monitor::FACTORY / 8];
        let mut screen = 0u64;
        call(factory, 0, std::ptr::from_mut(&mut screen).cast(), 0);
        self.object[monitor::INTERFACE / 8] = screen;
        let mut size = [0f32; 2];
        for slot in [3, 2] {
            call(screen, slot, size.as_mut_ptr().cast(), 0);
            assert!(size[0] > size[1] && size[1] > 0.0);
        }
        let mut pair = [1u64; 2];
        call(factory, 2, pair.as_mut_ptr().cast(), 0);
        assert_eq!(pair, [0; 2]);
    }

    fn number(&self, rva: u32) -> f32 {
        // SAFETY: função montada em `new`.
        let f: extern "system" fn(*mut c_void) -> f32 =
            unsafe { std::mem::transmute((self.base + u64::from(rva)) as usize) };
        f(std::ptr::null_mut())
    }

    fn build(&self, c: &mut Camera) -> Projection {
        // SAFETY: função montada em `new`.
        let f: extern "system" fn(*mut Camera) -> usize =
            unsafe { std::mem::transmute((self.base + u64::from(MATRICES)) as usize) };
        assert_eq!(f(c), 7);
        [0, 0x14, 0x20, 0x24].map(|at| get(c, camera::PROJECTION + at))
    }

    /// Um quadro: a trava, e a câmera do meio com as dos olhos. Devolve as projeções e a distância usada.
    fn frame(&self) -> (Projection, Option<([Projection; 2], f32)>) {
        let [own, stereo, _] = self.at::<[u8; 3]>(SWITCHES);
        let screen = self.object[monitor::INTERFACE / 8];
        let both = own != 0
            && stereo != 0
            && screen != 0
            && call(screen, 10, std::ptr::null_mut(), 0) as u8 != 0;
        let mut centre = plain();
        if !both {
            return (self.build(&mut centre), None);
        }
        let mut eye = [0f32; 3];
        call(screen, 1, eye.as_mut_ptr().cast(), 1);
        assert_eq!(eye[0], 32.0);
        let apart = self.number(SEPARATION);
        assert_eq!(self.number(WEAPON), apart);
        centre[camera::SEPARATION / 4] = apart.to_bits();
        centre[camera::CONVERGENCE / 4] = 0.5f32.to_bits();
        centre[camera::EYE / 4] = 0x100;
        let middle = self.build(&mut centre);
        let eyes = [1, 2].map(|kind| {
            let mut c = centre;
            c[camera::EYE / 4] = 0x200 | kind;
            self.build(&mut c)
        });
        (middle, Some((eyes, apart)))
    }
}

/// Chama a função `slot` da tabela do objeto.
fn call(object: u64, slot: usize, out: *mut c_void, right: u32) -> u64 {
    // SAFETY: objetos entregues pelo crate, com tabela de 16 funções.
    unsafe {
        let object = std::ptr::with_exposed_provenance::<*const usize>(object as usize);
        let f: extern "system" fn(*const c_void, *mut c_void, u32) -> u64 =
            std::mem::transmute(*(*object).add(slot));
        f(object.cast(), out, right)
    }
}

fn plain() -> Camera {
    let mut c = [0; camera::SIZE / 4];
    for (at, v) in [
        (camera::FOV, 59.2f32),
        (camera::ASPECT, 16.0 / 9.0),
        (camera::ZOOM, 1.0),
    ] {
        c[at / 4] = v.to_bits();
    }
    c
}

fn headset(apart: f32) -> Eyes {
    let eye = |x: f32, left: f32, right: f32| {
        let fov = Fov {
            left,
            right,
            up: 0.75,
            down: -0.95,
        };
        (Pose::new(Vec3::new(x, 1.7, 0.0), Quat::from_yaw(0.3)), fov)
    };
    Eyes::new([eye(0.0, -0.94, 0.7), eye(apart, -0.7, 0.94)]).unwrap()
}

#[test]
fn do_monitor_falso_ate_a_projecao_de_cada_olho() {
    let _g = alone();
    let mut game = Game::new();
    // Outro teste pode ter vindo antes, e aí já há um jogo falso preparado.
    if !ready() {
        assert!(turn_on(&headset(0.064)).is_err());
    }
    game.prepare().unwrap();
    assert!(turn_on(&headset(0.064)).unwrap_err().contains("ainda não"));
    game.start();
    assert!(ready());
    assert_eq!(FILLED.load(SeqCst), 80 * 72);
    // Preparado, mas desligado: o jogo desenha como sempre.
    let normal = game.frame();
    assert!(normal.1.is_none() && !drawing_both());
    assert_eq!(game.at::<[u8; 3]>(SWITCHES), [0; 3]);

    let eyes = headset(0.064);
    turn_on(&eyes).unwrap();
    let (middle, both) = game.frame();
    let (sides, apart) = both.unwrap();
    assert!((apart - 0.064).abs() < 1e-6 && drawing_both());
    for (p, f) in sides.iter().zip(eyes.rendered()) {
        // Cada borda da lente cai na borda da metade daquele olho.
        assert!((f.left.tan() * p[0] + p[2] + 1.0).abs() < 1e-4, "{p:?}");
        assert!((f.right.tan() * p[0] + p[2] - 1.0).abs() < 1e-4);
        assert!((f.up.tan() * p[1] + p[3] - 1.0).abs() < 1e-4);
        assert!((f.down.tan() * p[1] + p[3] + 1.0).abs() < 1e-4);
        assert!(middle[0] <= p[0] + 1e-6, "a câmera do meio cobre os olhos");
    }
    // Uma câmera sem olhos (tela do mundo) e uma sem perspectiva não mudam.
    assert_eq!(game.build(&mut plain()), normal.0);
    let mut flat = plain();
    flat[camera::FOV / 4] = 0;
    flat[camera::EYE / 4] = 0x100;
    let before = flat[camera::ASPECT / 4];
    game.build(&mut flat);
    assert_eq!(flat[camera::ASPECT / 4], before);

    // Tela inicial ou carregamento: uma imagem só, e os dois olhos de volta sem religar nada.
    pause(true);
    assert!(!drawing_both());
    assert_eq!(game.at::<[u8; 3]>(SWITCHES), [1, 0, 1]);
    pause(false);
    assert_eq!(game.at::<[u8; 3]>(SWITCHES), [1, 1, 1]);
    assert!(game.frame().1.is_some() && drawing_both());

    set_eyes(&headset(0.058));
    assert!((game.frame().1.unwrap().1 - 0.058).abs() < 1e-6);
    assert!(
        summary().contains(" 0 falhas, funções desconhecidas 0x0"),
        "{}",
        summary()
    );

    turn_off().unwrap();
    assert_eq!(game.frame(), normal);
    assert_eq!(game.number(WEAPON), 0.01);
    assert!(!drawing_both());
    layout::check(
        &ProcessMemory,
        game.base,
        &Layout {
            monitor: game.layout.grid,
            ..game.layout.clone()
        },
    )
    .expect("todo o código, menos o do monitor, volta a ser o original");
}

#[test]
fn liga_e_desliga_com_o_jogo_desenhando() {
    let _g = alone();
    let mut game = Game::new();
    game.prepare().unwrap();
    game.start();
    let stop = AtomicBool::new(false);
    let eyes = headset(0.064);
    std::thread::scope(|s| {
        for _ in 0..3 {
            s.spawn(|| {
                while !stop.load(SeqCst) {
                    // No quadro da troca cada olho pode sair com a lente antiga; nunca com lixo.
                    let mut c = plain();
                    c[camera::EYE / 4] = 0x201;
                    assert!(game.build(&mut c).iter().all(|v| v.abs() < 3.0));
                    assert!([0.02, eyes.separation].contains(&game.number(SEPARATION)));
                }
            });
        }
        for _ in 0..60 {
            turn_on(&eyes).unwrap();
            turn_on(&eyes).unwrap();
            turn_off().unwrap();
            turn_off().unwrap();
        }
        stop.store(true, SeqCst);
    });
    assert!(game.frame().1.is_none());
}

#[test]
fn tarde_demais_ou_codigo_diferente_nao_liga() {
    let _g = alone();
    let mut game = Game::new();
    game.start();
    assert!(game.prepare().unwrap_err().contains("próxima abertura"));
    for rva in [
        MONITOR + 3,
        GRID,
        SEPARATION + 4,
        WEAPON,
        MATRICES + 2,
        TABLE,
        TABLE + 8,
    ] {
        let game = Game::new();
        let at = std::ptr::with_exposed_provenance_mut::<u8>((game.base + u64::from(rva)) as usize);
        // SAFETY: byte do bloco deste jogo falso, que ninguém está executando.
        unsafe { *at ^= 1 };
        let error = game.prepare().unwrap_err();
        assert!(error.contains("esperad"), "{error}");
    }
}

#[test]
fn este_processo_nao_e_o_jogo() {
    let _g = alone();
    assert!(
        layout::verify(&ProcessMemory, mb_cyberpunk_rtti::memory::module_base())
            .unwrap_err()
            .contains("versão desconhecida")
    );
    // Sem jogo preparado antes, `prepare` diz o mesmo; com um, não faz nada.
    let _ = prepare();
}

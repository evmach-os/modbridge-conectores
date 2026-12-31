//! Um jogo de mentira: as quatro funções que o gancho usa, chamadas como o jogo chama.
#![cfg(all(windows, target_arch = "x86_64"))]

use std::ffi::c_void;
use std::hint::black_box;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::SeqCst};

use mb_cyberpunk_hud::flat::{BLOCK_BYTES, Block, Depth, Map, Panel, block, maps, world_map};
use mb_cyberpunk_hud::hook::{
    prepare_in, set_markers, set_single, summary, turn_off, turn_on, turn_on_single,
};
use mb_cyberpunk_hud::layout::{LAYOUTS, Layout, verify};
use mb_cyberpunk_rtti::memory::{ProcessMemory, module_base};
use mb_cyberpunk_stereo::Eyes;
use mb_cyberpunk_stereo::layout::Code;
use mb_vr::math::{Fov, Pose, Vec3};

static CALLS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static MEMORY: Mutex<Block> = Mutex::new([0.0; BLOCK_BYTES / 4]);
static FULL: AtomicBool = AtomicBool::new(false);

fn note(text: String) {
    CALLS.lock().unwrap().push(text);
}

fn calls() -> Vec<String> {
    std::mem::take(&mut CALLS.lock().unwrap())
}

#[inline(never)]
extern "system-unwind" fn canvas(
    this: *mut c_void,
    width: u32,
    height: u32,
    stages: u32,
    buffer: u32,
    eye: u8,
) {
    note(format!(
        "original {} {width} {height} {stages} {buffer} {eye}",
        black_box(this).addr()
    ));
}

#[inline(never)]
extern "system-unwind" fn open(buffer: *const u32, zero: u32, from: u32, bytes: u32) -> *mut u8 {
    // SAFETY: o gancho passa o endereço do número do buffer.
    note(format!("abre {} {zero} {from} {bytes}", unsafe { *buffer }));
    if FULL.load(SeqCst) {
        return std::ptr::null_mut();
    }
    MEMORY.lock().unwrap().as_mut_ptr().cast()
}

#[inline(never)]
extern "system-unwind" fn close(buffer: *const u32) {
    // SAFETY: idem.
    note(format!("fecha {}", unsafe { *buffer }));
}

#[inline(never)]
extern "system-unwind" fn bind(slot: u32, buffer: u32, stages: u32) {
    note(format!("liga {slot} {buffer} {stages}"));
}

/// Copia a entrada, para o teste ver o que chegou e o que saiu.
fn copy(out: *mut f32, point: *const f32) -> *mut f32 {
    // SAFETY: o teste passa dois números de cada lado.
    unsafe { out.cast::<[f32; 2]>().write(black_box(*point.cast())) };
    out
}

#[inline(never)]
extern "system-unwind" fn project(_: *mut c_void, out: *mut f32, point: *const f32) -> *mut f32 {
    copy(out, point)
}

/// O olho pedido, que tem de chegar à função do jogo.
static LAST_EYE: AtomicU8 = AtomicU8::new(0);

#[inline(never)]
extern "system-unwind" fn project_eye(
    v: *mut c_void,
    out: *mut f32,
    point: *const f32,
    eye: u8,
) -> *mut f32 {
    LAST_EYE.store(black_box((v, eye)).1, SeqCst);
    copy(out, point)
}

#[inline(never)]
extern "system-unwind" fn unproject(v: *mut c_void, out: *mut f32, point: *const f32) -> *mut f32 {
    black_box((v, 2));
    copy(out, point)
}

/// O que a composição usou, para o teste ver.
static USED: Mutex<[f32; 2]> = Mutex::new([0.0; 2]);

/// Acha os ajustes como o jogo: trabalho -> objeto -> vista -> ajustes.
#[inline(never)]
extern "system-unwind" fn compose(a: usize, work: *const *const View, c: usize, d: usize) -> usize {
    // SAFETY: o teste monta os três níveis.
    let view = unsafe { &**work };
    *USED.lock().unwrap() = view.settings[12..14].try_into().unwrap();
    black_box(a + c + d)
}

type Compose = extern "system-unwind" fn(usize, *const *const View, usize, usize) -> usize;

/// A vista e o objeto num só: a tabela na frente, os ajustes na ponta.
#[repr(C)]
struct View {
    table: *const [extern "system-unwind" fn(*const View) -> *const View; 5],
    gap: [usize; 0xF90 / 8 - 1],
    own: *const f32,
    settings: [f32; 40],
}

extern "system-unwind" fn itself(view: *const View) -> *const View {
    view
}

static BOTH: AtomicBool = AtomicBool::new(true);

fn eyes() -> Eyes {
    let eye = |x: f32, left: f32, right: f32| {
        let fov = Fov {
            left,
            right,
            up: 0.77,
            down: -0.96,
        };
        (Pose::new(Vec3::new(x, 0.0, 0.0), Default::default()), fov)
    };
    Eyes::new([eye(-0.032, -0.94, 0.7), eye(0.032, -0.7, 0.94)]).unwrap()
}

#[test]
fn o_hud_de_cada_olho_vai_para_o_seu_lugar_e_volta() {
    // Este executável não é o jogo: nada liga.
    assert!(verify(&ProcessMemory, module_base()).is_err());
    assert!(turn_on(&eyes()).is_err());

    let all = [
        canvas as *const () as usize,
        open as *const () as usize,
        close as *const () as usize,
        bind as *const () as usize,
        project as *const () as usize,
        project_eye as *const () as usize,
        unproject as *const () as usize,
        compose as *const () as usize,
    ];
    let base = all.iter().min().unwrap() & !0xFFFF;
    let code = |at: usize| Code {
        name: "falsa",
        rva: (at - base) as u32,
        len: 0,
        sha256: "",
    };
    let layout: &'static Layout = Box::leak(Box::new(Layout {
        canvas: code(all[0]),
        open: code(all[1]),
        close: code(all[2]),
        bind: code(all[3]),
        project: code(all[4]),
        project_eye: code(all[5]),
        unproject: code(all[6]),
        compose: code(all[7]),
        ..LAYOUTS[0].clone()
    }));
    // SAFETY: funções deste executável, com as assinaturas do formato.
    unsafe { prepare_in(base as u64, layout, || BOTH.load(SeqCst)) }.unwrap();

    let f: extern "system-unwind" fn(*mut c_void, u32, u32, u32, u32, u8) = black_box(canvas);
    let draw = |eye: u8| {
        f(std::ptr::without_provenance_mut(7), 2560, 1440, 3, 99, eye);
        calls()
    };
    let original = |eye: u8| vec![format!("original 7 2560 1440 3 99 {eye}")];
    assert_eq!(draw(1), original(1));

    turn_on(&eyes()).unwrap();
    let maps = maps(&eyes(), &Panel::new(16.0 / 9.0));
    for eye in [1u8, 2] {
        assert_eq!(
            draw(eye),
            ["abre 99 0 0 864", "fecha 99", "liga 1 99 3"].map(String::from)
        );
        let expected = block(2560, 1440, eye, &maps[usize::from(eye - 1)]);
        assert_eq!(
            MEMORY.lock().unwrap().map(f32::to_bits),
            expected.map(f32::to_bits)
        );
    }
    // Uma imagem só, como nos menus: fica com o jogo.
    assert_eq!(draw(0), original(0));
    // Sem memória para o bloco, o jogo faz do jeito dele.
    FULL.store(true, SeqCst);
    assert_eq!(draw(1)[1..], original(1));
    FULL.store(false, SeqCst);
    assert_eq!(summary(), "HUD: esquerda 1, direita 1, 0 falhas");

    // A curva sai só durante a composição; o que o jogo guarda volta como era.
    let table = [itself as extern "system-unwind" fn(*const View) -> *const View; 5];
    let mut view = Box::new(View {
        table: &table,
        gap: [0; _],
        own: std::ptr::null(),
        settings: [0.5; 40],
    });
    view.own = view.settings.as_ptr();
    let view: *mut View = Box::into_raw(view);
    let compose = || {
        assert_eq!(
            black_box(compose as Compose)(1, &view.cast_const(), 3, 4),
            8
        );
        // SAFETY: vive até o fim do teste.
        assert_eq!(unsafe { (*view).settings }, [0.5; 40]);
        *USED.lock().unwrap()
    };
    assert_eq!(compose(), [0.0; 2]);

    // Pontos do mundo: vão para o painel, voltam pelo caminho inverso, e com uma imagem só não mudam.
    type Point = extern "system-unwind" fn(*mut c_void, *mut f32, *const f32) -> *mut f32;
    let ask = |f: Point| {
        let (point, mut out) = ([0.25f32, -0.5], [0.0f32; 2]);
        black_box(f)(std::ptr::null_mut(), out.as_mut_ptr(), point.as_ptr());
        out
    };
    type EyePoint = extern "system-unwind" fn(*mut c_void, *mut f32, *const f32, u8) -> *mut f32;
    let ask_eye = |eye: u8| {
        let (point, mut out) = ([0.25f32, -0.5], [0.0f32; 2]);
        black_box(project_eye as EyePoint)(
            std::ptr::null_mut(),
            out.as_mut_ptr(),
            point.as_ptr(),
            eye,
        );
        assert_eq!(LAST_EYE.load(SeqCst), eye);
        out
    };
    let world = world_map(&eyes(), &Panel::new(16.0 / 9.0));
    let here = [0.25, -0.5];
    assert_eq!(ask(project), world.apply(here));
    // Por um olho, sai o mesmo lugar mais a distância do ponto.
    assert_eq!(ask_eye(0), world.apply(here));
    let depth = Depth::of(&eyes(), &Panel::new(16.0 / 9.0));
    for eye in [1u8, 2] {
        let mut at = world.apply(here);
        at[0] += depth[usize::from(eye - 1)].shift(here[0], here[0]);
        assert_eq!(ask_eye(eye), at);
    }
    assert_eq!(ask(unproject), world.undo(here));
    BOTH.store(false, SeqCst);
    assert_eq!([ask(project), ask_eye(1), ask(unproject)], [here; 3]);
    BOTH.store(true, SeqCst);

    turn_off().unwrap();
    assert_eq!(ask(project), here);
    assert_eq!(compose(), [0.5; 2]);
    assert_eq!(draw(2), original(2));
    turn_on(&eyes()).unwrap();
    assert_eq!(draw(2).len(), 3);
    // Uma imagem só: não vale com os dois olhos ligados, nem sem os ganchos.
    let map = Map {
        scale: [0.5, 0.4],
        offset: [0.1, -0.2],
    };
    let ours = Some((map, [2560, 1440]));
    set_single(ours);
    assert_eq!(draw(0), original(0));
    turn_off().unwrap();
    set_single(ours);
    assert_eq!(draw(0), original(0));

    turn_on_single().unwrap();
    assert_eq!(draw(0), original(0));
    set_single(ours);
    BOTH.store(false, SeqCst);
    assert_eq!(draw(0).len(), 3);
    let expected = block(2560, 1440, 0, &map);
    assert_eq!(
        MEMORY.lock().unwrap().map(f32::to_bits),
        expected.map(f32::to_bits)
    );
    // O marcador continua no seu ponto da imagem.
    let back = map.apply(ask(project));
    assert!((back[0] - here[0]).abs() < 1e-6 && (back[1] - here[1]).abs() < 1e-6);
    // Uma telinha interna, de outro tamanho, fica como está.
    set_single(Some((map, [302, 302])));
    assert_eq!(draw(0), original(0));
    set_single(None);
    assert_eq!((draw(0), ask(project)), (original(0), here));
    // Só os marcadores: a tela do HUD fica inteira.
    set_markers(Some(map));
    assert_eq!(draw(0), original(0));
    let back = map.apply(ask(project));
    assert!((back[0] - here[0]).abs() < 1e-6 && (back[1] - here[1]).abs() < 1e-6);
    set_markers(None);
    assert_eq!(ask(project), here);
    turn_off().unwrap();
}

//! Um Streamline de mentira, chamado como o jogo chama: um `slSetTag` por buffer e depois `slEvaluateFeature`.
#![cfg(all(windows, target_arch = "x86_64"))]

use std::ffi::c_void;
use std::hint::black_box;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

use mb_cyberpunk_stereo::depth::{Frame, stop, summary, watch, watch_in};

static CALLS: AtomicU32 = AtomicU32::new(0);
type Seen = (usize, u32, [u32; 4], bool, Option<usize>, usize, bool);
static SEEN: Mutex<Vec<Seen>> = Mutex::new(Vec::new());

#[inline(never)]
extern "system-unwind" fn set_tag(
    v: *const c_void,
    t: *const c_void,
    n: u32,
    c: *mut c_void,
) -> i32 {
    CALLS.fetch_add(black_box(1), SeqCst);
    black_box((v, t, n, c));
    3
}
#[inline(never)]
extern "system-unwind" fn evaluate(
    f: u32,
    t: *const c_void,
    i: *const *const c_void,
    n: u32,
    c: *mut c_void,
) -> i32 {
    CALLS.fetch_add(black_box(100), SeqCst);
    black_box((f, t, i, n, c));
    5
}

fn listener(f: &Frame) {
    SEEN.lock().unwrap().push((
        f.depth.resource.addr(),
        f.depth.state,
        f.depth.extent,
        f.depth.until_present,
        f.motion.map(|m| m.resource.addr()),
        f.frame.addr(),
        f.ray_reconstruction,
    ));
}

/// Como em 0x34A7390: um buffer por chamada.
fn tag(viewport: u32, list: usize, buffer: u32, native: usize, lifecycle: u32) {
    let mut resource = [0u64; 0x70 / 8];
    resource[0x28 / 8] = native as u64;
    resource[0x40 / 8] = 0xC0;
    let mut tag = [0u64; 8];
    tag[4] = resource.as_ptr().expose_provenance() as u64;
    tag[5] = u64::from(buffer) | u64::from(lifecycle) << 32;
    tag[7] = 1707 | 960 << 32;
    let mut view = [0u64; 5];
    view[4] = u64::from(viewport);
    let f: extern "system-unwind" fn(*const c_void, *const c_void, u32, *mut c_void) -> i32 =
        black_box(set_tag);
    let list = std::ptr::without_provenance_mut(list);
    assert_eq!(f(view.as_ptr().cast(), tag.as_ptr().cast(), 1, list), 3);
}

fn draw(feature: u32, viewport: u32, list: usize, frame: usize) {
    let mut view = [0u64; 5];
    view[4] = u64::from(viewport);
    let inputs = [view.as_ptr().cast::<c_void>()];
    let f: extern "system-unwind" fn(
        u32,
        *const c_void,
        *const *const c_void,
        u32,
        *mut c_void,
    ) -> i32 = black_box(evaluate);
    let frame = std::ptr::without_provenance(frame);
    assert_eq!(
        f(
            feature,
            frame,
            inputs.as_ptr(),
            1,
            std::ptr::without_provenance_mut(list)
        ),
        5
    );
}

#[test]
fn a_profundidade_chega_com_o_quadro_certo() {
    assert!(
        watch(listener)
            .unwrap_err()
            .contains("não usa o Streamline")
    );
    // SAFETY: funções deste teste, com as assinaturas certas.
    unsafe {
        watch_in(
            set_tag as *const () as usize,
            evaluate as *const () as usize,
            listener,
        )
    }
    .unwrap();

    for (buffer, native, lifecycle) in [(3, 0x30, 1), (1, 0x10, 1), (4, 0x40, 1), (0, 0xD0, 1)] {
        tag(0, 0x1000, buffer, native, lifecycle);
    }
    draw(0, 0, 0x1000, 0xF1);
    // Com Ray Reconstruction, e valendo só naquele instante.
    tag(0, 0x1000, 0, 0xD1, 0);
    // O jogo tira um buffer que não usa, sem dizer a lista.
    tag(0, 0, 0x28, 0, 1);
    draw(1001, 0, 0x1000, 0xF2);
    let extent = [0, 0, 1707, 960];
    assert_eq!(
        *SEEN.lock().unwrap(),
        [
            (0xD0, 0xC0, extent, true, Some(0x10), 0xF1, false),
            (0xD1, 0xC0, extent, false, None, 0xF2, true),
        ]
    );

    SEEN.lock().unwrap().clear();
    draw(0, 0, 0x1000, 0xF3); // sem buffers novos: não repete os antigos
    tag(0, 0x1000, 0, 0xD2, 1);
    draw(0, 7, 0x1000, 0xF4); // outra vista
    tag(0, 0x1000, 0, 0xD2, 1);
    draw(0, 0, 0x2000, 0xF5); // outra lista
    tag(0, 0x1000, 0, 0xD2, 1);
    tag(0, 0x1000, 0, 0, 1);
    draw(0, 0, 0x1000, 0xF6); // o jogo tirou o buffer
    tag(0, 0x1000, 0, 0xD2, 1);
    draw(1000, 0, 0x1000, 0xF7); // outro recurso do Streamline
    assert!(SEEN.lock().unwrap().is_empty());
    assert!(summary().ends_with("2 quadros, 4 sem"), "{}", summary());

    stop();
    let before = CALLS.load(SeqCst);
    tag(0, 0x1000, 0, 0xD3, 1);
    draw(0, 0, 0x1000, 0xF8);
    assert!(SEEN.lock().unwrap().is_empty());
    assert_eq!(CALLS.load(SeqCst), before + 101);
}

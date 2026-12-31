//! A lente larga com funções falsas no lugar das do jogo.
#![cfg(all(windows, target_arch = "x86_64"))]

use std::ffi::c_void;
use std::sync::Mutex;

use mb_cyberpunk_stereo::eyes::camera;
use mb_cyberpunk_stereo::layout::{Code, Wide};
use mb_cyberpunk_stereo::{layer, wide};
use mb_vr::head::FOLLOWING;
use mb_vr::math::Fov;

/// O que chegou às funções do jogo.
static MUNDO: Mutex<Vec<[f32; 5]>> = Mutex::new(Vec::new());
static PLANO: Mutex<Vec<[f32; 8]>> = Mutex::new(Vec::new());

unsafe fn numero(p: *const u8, em: usize) -> f32 {
    // SAFETY: os testes passam blocos do tamanho certo.
    unsafe { p.add(em).cast::<f32>().read_unaligned() }
}

#[inline(never)]
extern "system-unwind" fn mundo(out: *mut u8, dados: *const u8, _: *const c_void) -> *mut u8 {
    // SAFETY: como em `numero`.
    unsafe {
        MUNDO
            .lock()
            .unwrap()
            .push([0x38, 0x3C, 0x30, 0x34, 0x48].map(|em| numero(dados, em)));
        let aspecto = numero(dados, 0x3C);
        out.add(camera::ASPECT)
            .cast::<f32>()
            .write_unaligned(aspecto);
    }
    out
}

#[inline(never)]
extern "system-unwind" fn plano(lente: *const f32, _: *mut u8) -> usize {
    // SAFETY: como em `numero`.
    PLANO
        .lock()
        .unwrap()
        .push(std::array::from_fn(|i| unsafe { lente.add(i).read() }));
    7
}

#[test]
fn a_vista_e_os_planos_ganham_a_lente_e_o_jogo_fica_como_estava() {
    let (a, b) = (mundo as *const () as u64, plano as *const () as u64);
    let base = a.min(b) & !0xFFF;
    let codigo = |em: u64| Code {
        name: "falsa",
        rva: (em - base) as u32,
        len: 0,
        sha256: "",
    };
    let layout = Wide {
        timestamp: 0,
        camera: codigo(a),
        plane: codigo(b),
    };
    let lado = 50f32.to_radians();
    let lente = Fov {
        left: -lado,
        right: lado,
        up: 0.7,
        down: -0.9,
    };
    let mut dados = [0f32; 0x28];
    (dados[14], dados[15], dados[18]) = (60.0, 1.78, 1.2);
    let mut arma = [0f32; 16];
    arma[..8].copy_from_slice(&[45.0, 1.1, 0.0, 0.0, 0.1, 0.9, 0.01, 100.0]);
    let mut camera_do_jogo = [0u8; camera::SIZE];
    // Ponteiros opacos: o compilador não pode pular a função trocada.
    let mundo = std::hint::black_box(mundo as extern "system-unwind" fn(_, _, _) -> _);
    let plano = std::hint::black_box(plano as extern "system-unwind" fn(_, _) -> usize);
    let mut quadro = |dados: &[f32; 0x28]| {
        let out = camera_do_jogo.as_mut_ptr();
        assert_eq!(mundo(out, dados.as_ptr().cast(), std::ptr::null()), out);
        assert_eq!(plano(arma.as_ptr(), out), 7);
        (
            MUNDO.lock().unwrap().pop().unwrap(),
            PLANO.lock().unwrap().pop().unwrap(),
        )
    };
    let original = quadro(&dados);
    assert_eq!(original.0, [60.0, 1.78, 0.0, 0.0, 1.2]);
    for _ in 0..3 {
        // SAFETY: funções deste arquivo, com as assinaturas pedidas.
        unsafe { wide::turn_on_in(base, Ok(&layout), lente) }.unwrap();
        FOLLOWING.stop("teste");
        assert_eq!(quadro(&dados), original, "no menu, a lente do jogo");
        FOLLOWING.publish(Some(1.0));
        let antes = dados;
        let (m, p) = quadro(&dados);
        assert_eq!(dados, antes, "os dados do jogo não mudam");
        let altura = 0.7f32.tan() + 0.9f32.tan();
        assert!((m[0].to_radians() / 2.0).tan() * 2.0 - altura < 1e-4);
        assert!((m[1] - 2.0 * lado.tan() / altura).abs() < 1e-4);
        assert!(m[2] == 0.0 && m[3] > 0.0 && m[4] == 1.0);
        assert_eq!([p[0], p[1], p[2], p[3]], [m[0], 1.0, m[2], m[3]]);
        assert_eq!(
            p[4..],
            [0.1, 0.9, 0.01, 100.0],
            "o resto do plano é do jogo"
        );
        let maos = wide::hands_depth().unwrap();
        assert_eq!((maos.scale, maos.offset, maos.near), (0.1, 0.9, 0.01));
        // A vista de quem joga: a câmera do plano 2 e, na tabela, a lente dele.
        let mut vista = vec![0u64; 0x2500 / 8];
        let lentes = 0x2470 / 8;
        (vista[lentes + 2], vista[lentes + 4]) = (arma.as_ptr() as u64, arma.as_ptr() as u64);
        let mut chamou = |plano_n: usize| {
            let camera = vista
                .as_mut_ptr()
                .cast::<u8>()
                .wrapping_add(0xE0 + plano_n * 0x3E0);
            // SAFETY: dentro de `vista`.
            unsafe { camera.add(camera::ASPECT).cast::<f32>().write(m[1]) };
            plano(arma.as_ptr(), camera);
            PLANO.lock().unwrap().pop().is_some()
        };
        assert!(chamou(2), "desligado, o plano é do jogo");
        layer::join(true, false);
        assert!(!chamou(2), "a câmera fica a do mundo");
        assert_eq!(wide::hands_depth(), None);
        assert!(chamou(1), "o plano do fundo é do jogo");
        layer::join(false, false);
        // Com os dois olhos, quem manda é o outro modo.
        let mut dois = dados;
        dois[19] = f32::from_bits(4);
        assert_eq!(quadro(&dois), original);
        wide::turn_off().unwrap();
        assert_eq!(quadro(&dados), original);
    }
}

/// Começa como a do jogo e devolve o número da lista.
#[unsafe(naked)]
extern "C" fn lista(_dados: u64, _peca: u32, _passada: u32, _plano: u8) -> u32 {
    core::arch::naked_asm!(
        "mov [rsp + 8], rbx",
        "mov [rsp + 0x10], rbp",
        "movzx eax, r9b",
        "lea r10d, [r8 + r8 * 4]",
        "lea eax, [rax + r10 * 2]",
        "mov rbx, [rsp + 8]",
        "ret",
    )
}

#[test]
fn so_a_primeira_pessoa_muda_de_lista() {
    let lista = std::hint::black_box(lista as extern "C" fn(u64, u32, u32, u8) -> u32);
    let todas = || [0, 1, 2, 3].map(|plano| lista(7, 9, 3, plano));
    // SAFETY: a função acima recebe o plano no quarto argumento.
    unsafe { layer::watch_list_at(lista as usize) }.unwrap();
    assert_eq!(todas(), [30, 31, 32, 33]);
    layer::join(false, true);
    assert_eq!(todas(), [30, 31, 30, 33]);
    layer::join(false, false);
    assert_eq!(todas(), [30, 31, 32, 33]);
}

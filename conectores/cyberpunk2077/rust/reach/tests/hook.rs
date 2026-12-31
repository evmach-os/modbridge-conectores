//! O gancho no meio de uma função, com o mesmo trecho do jogo numa função nossa.
#![cfg(all(windows, target_arch = "x86_64"))]

use std::arch::naked_asm;

use mb_cyberpunk_reach::look;
use mb_vr::math::{Quat, Vec3};

/// Escreve a câmera e volta: o papel da função que o jogo chama ali.
extern "system" fn camera(out: *mut [f32; 8]) {
    // SAFETY: `fake` passa a memória dela.
    unsafe { *out = [1.0, 2.0, 3.0, 1.0, 0.0, 0.0, 0.0, 1.0] };
}

/// O trecho do jogo: mesma pilha, mesmos registradores e as mesmas duas instruções trocadas pelo salto.
#[unsafe(naked)]
unsafe extern "system" fn fake(user: *const u64, out: *mut [f32; 4], marker: u64) -> u64 {
    naked_asm!(
        "push rbp",
        "push rbx",
        "push rsi",
        "push rdi",
        "sub rsp, 0xF8",
        "lea rbp, [rsp + 0xB0]",
        "mov rsi, rcx",
        "mov rdi, rdx",
        "mov rbx, r8",
        "lea rcx, [rbp - 0x70]",
        "call {camera}",
        ".globl modbridge_test_look_site",
        "modbridge_test_look_site:",
        "movaps xmm4, xmmword ptr [rbp - 0x60]",
        "lea rcx, [rsp + 0x50]",
        "movups xmmword ptr [rdi], xmm4",
        "mov rax, rbx",
        "add rsp, 0xF8",
        "pop rdi",
        "pop rsi",
        "pop rbx",
        "pop rbp",
        "ret",
        camera = sym camera,
    )
}

unsafe extern "system" {
    fn modbridge_test_look_site();
}

fn forward(user: &[u64; 4]) -> Vec3 {
    let mut out = [0.0; 4];
    // SAFETY: `fake` segue a convenção de chamada; os dois ponteiros são nossos.
    assert_eq!(unsafe { fake(user.as_ptr(), &mut out, 0xC0FFEE) }, 0xC0FFEE);
    let [x, y, z, w] = out;
    Quat::new(x, y, z, w).rotate(Vec3::new(0.0, 1.0, 0.0))
}

#[test]
fn o_olhar_vai_para_o_alvo_e_volta() {
    let player = Box::new(0u64);
    let other = Box::new(0u64);
    let address = |b: &u64| std::ptr::from_ref(b).expose_provenance() as u64;
    let user = [0, 1, address(&player), 0];
    let stranger = [0, 2, address(&other), 0];
    let ahead = Vec3::new(0.0, 1.0, 0.0);
    assert!((forward(&user) - ahead).length() < 1e-5);

    // SAFETY: o ponto logo depois da chamada em `fake`, neste executável.
    unsafe { look::install(modbridge_test_look_site as *const () as usize) }.unwrap();
    assert!((forward(&user) - ahead).length() < 1e-5, "sem alvo, igual");

    look::aim(address(&player), Vec3::new(2.0, 3.0, 3.0));
    let side = Vec3::new(1.0, 1.0, 0.0) * 0.5f32.sqrt();
    for _ in 0..1000 {
        assert!((forward(&user) - side).length() < 1e-5);
        assert!((forward(&stranger) - ahead).length() < 1e-5, "outro dono");
    }
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!((forward(&user) - ahead).length() < 1e-5, "o alvo venceu");

    look::turn_off().unwrap();
    look::aim(address(&player), Vec3::new(2.0, 3.0, 3.0));
    assert!((forward(&user) - ahead).length() < 1e-5, "desligado");
}

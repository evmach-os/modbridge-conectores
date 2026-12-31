//! O "monitor 3D" que o jogo consulta: dois objetos com tabela virtual, no formato do Visual C++. Não aloca nem espera.

use std::sync::atomic::{AtomicU32, Ordering::*};

use crate::hook;

const SLOTS: usize = 16;

/// Chamadas a funções fora das que conhecemos, um bit por posição: metade de baixo do monitor, de cima da fábrica.
pub static UNKNOWN: AtomicU32 = AtomicU32::new(0);

#[repr(C)]
pub struct Object {
    table: &'static [usize; SLOTS],
}

#[repr(transparent)]
struct Slot(*const ());
// SAFETY: endereços de funções, nunca escritos.
unsafe impl Sync for Table {}
#[repr(transparent)]
struct Table([Slot; SLOTS]);

static MONITOR: Table = Table([
    Slot(unknown::<0> as *const ()),
    Slot(eye_position as *const ()),
    Slot(resolution as *const ()),
    Slot(physical_size as *const ()),
    Slot(unknown::<4> as *const ()),
    Slot(unknown::<5> as *const ()),
    Slot(monitor_rect as *const ()),
    Slot(unknown::<7> as *const ()),
    Slot(unknown::<8> as *const ()),
    Slot(nothing as *const ()),
    Slot(available as *const ()),
    Slot(unknown::<11> as *const ()),
    Slot(release as *const ()),
    Slot(unknown::<13> as *const ()),
    Slot(unknown::<14> as *const ()),
    Slot(unknown::<15> as *const ()),
]);
static FACTORY: Table = Table([
    Slot(create_monitor as *const ()),
    Slot(unknown::<17> as *const ()),
    Slot(create_weaver as *const ()),
    Slot(unknown::<19> as *const ()),
    Slot(unknown::<20> as *const ()),
    Slot(unknown::<21> as *const ()),
    Slot(unknown::<22> as *const ()),
    Slot(unknown::<23> as *const ()),
    Slot(unknown::<24> as *const ()),
    Slot(unknown::<25> as *const ()),
    Slot(unknown::<26> as *const ()),
    Slot(unknown::<27> as *const ()),
    Slot(release as *const ()),
    Slot(unknown::<29> as *const ()),
    Slot(unknown::<30> as *const ()),
    Slot(unknown::<31> as *const ()),
]);

const fn table(t: &'static Table) -> &'static [usize; SLOTS] {
    // SAFETY: `Slot` e `Table` são transparentes, e um ponteiro de função cabe exato em `usize`.
    unsafe { &*std::ptr::from_ref(t).cast() }
}

static THE_MONITOR: Object = Object {
    table: table(&MONITOR),
};
static THE_FACTORY: Object = Object {
    table: table(&FACTORY),
};

/// A biblioteca do monitor exporta estas duas.
pub extern "system" fn create_factory() -> *const Object {
    &THE_FACTORY
}
pub extern "system" fn destroy_factory(_: *const Object) {}

extern "system" fn unknown<const N: u32>(_: *const Object) -> u64 {
    UNKNOWN.fetch_or(1 << N, Relaxed);
    0
}

extern "system" fn create_monitor(_: *const Object, out: *mut *const Object) -> *mut *const Object {
    // SAFETY: espaço para um ponteiro, dado pelo jogo.
    unsafe { out.write_unaligned(&THE_MONITOR) };
    out
}

/// Quem entrelaça a imagem para a tela do monitor: não temos.
extern "system" fn create_weaver(_: *const Object, out: *mut [usize; 2]) -> *mut [usize; 2] {
    // SAFETY: o par de ponteiros que o jogo espera, dado por ele.
    unsafe { out.write_unaligned([0; 2]) };
    out
}

/// Os objetos são estáticos: não há o que liberar.
extern "system" fn release(this: *const Object, _: u32) -> *const Object {
    this
}

/// Milímetros. A posição de verdade é a dos ganchos: aqui só precisa ser plausível.
extern "system" fn eye_position(_: *const Object, out: *mut [f32; 3], right: u8) -> *mut [f32; 3] {
    let x = if right != 0 { 32.0 } else { -32.0 };
    // SAFETY: três números, no espaço dado pelo jogo.
    unsafe { out.write_unaligned([x, 0.0, 600.0]) };
    out
}

extern "system" fn resolution(_: *const Object, out: *mut [f32; 2]) -> *mut [f32; 2] {
    // SAFETY: dois números, no espaço dado pelo jogo.
    unsafe { out.write_unaligned([3840.0, 2160.0]) };
    out
}

/// Centímetros, de um monitor de 27 polegadas.
extern "system" fn physical_size(_: *const Object, out: *mut [f32; 2]) -> *mut [f32; 2] {
    // SAFETY: idem.
    unsafe { out.write_unaligned([59.77, 33.62]) };
    out
}

/// Zerado: não corresponde a nenhum monitor, e o jogo não troca o modo da tela.
extern "system" fn monitor_rect(_: *const Object, out: *mut [i64; 4]) -> *mut [i64; 4] {
    // SAFETY: quatro números, no espaço dado pelo jogo.
    unsafe { out.write_unaligned([0; 4]) };
    out
}

extern "system" fn nothing(_: *const Object) -> u64 {
    0
}

/// A trava, perguntada a cada quadro.
extern "system" fn available(_: *const Object) -> u8 {
    u8::from(hook::asked())
}

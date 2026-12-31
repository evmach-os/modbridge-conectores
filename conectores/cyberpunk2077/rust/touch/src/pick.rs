//! A função do jogo que diz que ponto de uma tela um raio acerta: a mesma que ele usa com o olhar.
//!
//! Ela relê do componente o que ele mostra e usa sem conferir: se o jogo desmonta a tela, é queda. Por isso `Face` segura
//! os dois objetos e entrega à função uma cópia do componente, que ninguém muda no meio.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

use mb_cyberpunk_call::Held;
use mb_cyberpunk_rtti::memory::{Memory, ProcessMemory, is_object_address, module_base};

use crate::layout::{self, Layout};
use mb_vr_hands::touch::glass::Ray;

/// A resposta do jogo. Os dois primeiros campos são referências fracas: a tela e o componente.
#[repr(C)]
#[derive(Default)]
struct Answer {
    window: [u64; 2],
    component: [u64; 2],
    /// O ponto, nas medidas da tela.
    at: [f32; 2],
    rest: [f32; 4],
}
const _: () = assert!(size_of::<Answer>() == 0x38);

type F = unsafe extern "system" fn(
    *const c_void,
    *const [u64; 2],
    *const Ray,
    *mut Answer,
    *mut bool,
) -> u8;
type Shown = unsafe extern "system" fn(*const c_void, *mut [u64; 2]) -> *mut [u64; 2];
type Release = unsafe extern "system" fn(*mut [u64; 2]);

/// O começo do componente: tudo o que as duas funções leem dele. Elas não chamam nenhuma função dele nem escrevem nele.
type Copy = [u128; 0x390 / 16];
/// Onde fica, no componente, a referência ao que ele mostra.
const SHOWN: usize = 0x140;

/// As funções do jogo.
#[derive(Clone, Copy)]
struct Calls {
    mesh: F,
    plane: F,
    shown: Shown,
    release: Release,
}

pub struct Picker {
    calls: Calls,
    /// Uma só para sempre: o jogo solta as referências da resposta anterior ao escrever a nova. A última fica: são só dois
    /// contadores, e soltá-los exigiria outra função dele. O endereço do componente nela é o da cópia: não o use.
    answer: Answer,
    copy: Box<Copy>,
}

/// Uma referência forte: objeto e contador.
struct Strong {
    pair: [u64; 2],
    release: Release,
}

impl Strong {
    /// A partir de uma referência fraca, como o jogo faz: só soma se ainda houver quem segure o objeto.
    ///
    /// # Safety
    /// `weak` é uma referência fraca do jogo, viva: ela mantém o contador.
    unsafe fn upgrade(weak: [u64; 2], release: Release) -> Option<Self> {
        let [object, count] = weak;
        if !is_object_address(object) || !is_object_address(count) {
            return None;
        }
        // SAFETY: contrato desta função; o jogo também só mexe no contador com operações atômicas.
        let count =
            unsafe { AtomicU32::from_ptr(std::ptr::with_exposed_provenance_mut(count as usize)) };
        let more = |n| (n != 0).then(|| n + 1);
        count.try_update(SeqCst, SeqCst, more).ok()?;
        Some(Self {
            pair: weak,
            release,
        })
    }
}

impl Drop for Strong {
    fn drop(&mut self) {
        // SAFETY: a referência é nossa e é solta uma vez só.
        unsafe { (self.release)(&mut self.pair) };
    }
}

/// Uma tela pronta para receber raios. Nada dela some enquanto isto existir.
pub struct Face<'a> {
    calls: Calls,
    answer: &'a mut Answer,
    copy: &'a Copy,
    component: Strong,
    _shown: Strong,
}

impl Picker {
    pub fn open() -> Result<(Self, &'static Layout), String> {
        let base = module_base();
        let layout = layout::verify(&ProcessMemory, base)?;
        let at = |rva: u32| base as usize + rva as usize;
        // SAFETY: `verify` conferiu cada byte das quatro, e elas têm estas assinaturas.
        let calls = unsafe {
            Calls {
                mesh: std::mem::transmute::<usize, F>(at(layout.mesh.0)),
                plane: std::mem::transmute::<usize, F>(at(layout.plane.0)),
                shown: std::mem::transmute::<usize, Shown>(at(layout.shown.0)),
                release: std::mem::transmute::<usize, Release>(at(layout.release.0)),
            }
        };
        Ok((Self::new(calls), layout))
    }

    fn new(calls: Calls) -> Self {
        Self {
            calls,
            answer: Answer::default(),
            copy: Box::new([0; _]),
        }
    }

    /// `component` é uma referência fraca a um `WorldWidgetComponent`, na thread do jogo. `None` = a tela já foi desmontada.
    pub fn face(&mut self, component: &Held) -> Option<Face<'_>> {
        component.object()?;
        // SAFETY: uma referência a um objeto é o par (objeto, contador), e está viva.
        unsafe { self.hold(component.as_ptr().cast::<[u64; 2]>().read()) }
    }

    /// # Safety
    /// `weak` é uma referência fraca viva a um `WorldWidgetComponent`.
    unsafe fn hold(&mut self, weak: [u64; 2]) -> Option<Face<'_>> {
        let release = self.calls.release;
        // SAFETY: contrato desta função.
        let component = unsafe { Strong::upgrade(weak, release) }?;
        let mut shown = Strong {
            pair: [0; 2],
            release,
        };
        let object = std::ptr::with_exposed_provenance(component.pair[0] as usize);
        // SAFETY: o componente está seguro; a função escreve a referência no lugar vazio.
        unsafe { (self.calls.shown)(object, &mut shown.pair) };
        if shown.pair.contains(&0) {
            return None;
        }
        // SAFETY: a memória é nossa, e qualquer byte serve.
        let bytes = unsafe {
            std::slice::from_raw_parts_mut(self.copy.as_mut_ptr().cast::<u8>(), size_of::<Copy>())
        };
        if !ProcessMemory.read(component.pair[0], bytes) {
            return None;
        }
        // O que seguramos, e não o que estiver lá agora.
        for (i, word) in shown.pair.iter().enumerate() {
            bytes[SHOWN + 8 * i..][..8].copy_from_slice(&word.to_le_bytes());
        }
        Some(Face {
            calls: self.calls,
            answer: &mut self.answer,
            copy: &self.copy,
            component,
            _shown: shown,
        })
    }
}

impl Face<'_> {
    /// Onde o raio cai na tela.
    pub fn pick(&mut self, ray: &Ray) -> Option<[f32; 2]> {
        let at = std::ptr::from_ref(self.copy).expose_provenance() as u64;
        let component = [at, self.component.pair[1]];
        // Cada função recusa as telas da outra.
        for f in [self.calls.mesh, self.calls.plane] {
            let mut mirrored = false;
            // SAFETY: a cópia tem tudo o que as duas leem do componente, e os objetos dela estão seguros; elas só escrevem em
            // `answer`.
            let hit = unsafe {
                f(
                    std::ptr::null(),
                    &component,
                    ray,
                    &mut *self.answer,
                    &mut mirrored,
                )
            };
            if hit != 0 {
                let at = self.answer.at;
                return at.iter().all(|v| v.is_finite()).then_some(at);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    const RAY: Ray = Ray {
        origin: [0.0; 3],
        direction: [0.0, 1.0, 0.0],
    };
    /// O que a função de mentira responde onde a do jogo cairia.
    const CRASH: f32 = -1.0;

    /// Um objeto do jogo: ele mesmo em +0x08 e o contador em +0x10.
    struct Object {
        words: Box<[AtomicU64; 0x80]>,
        /// Fortes e fracas.
        count: Box<[AtomicU32; 2]>,
    }

    impl Object {
        fn new() -> Self {
            let o = Self {
                words: Box::new([const { AtomicU64::new(0) }; 0x80]),
                count: Box::new([AtomicU32::new(1), AtomicU32::new(1)]),
            };
            o.set(0x08, o.pair()[0]);
            o.set(0x10, o.pair()[1]);
            o
        }

        fn pair(&self) -> [u64; 2] {
            [
                self.words.as_ptr().expose_provenance() as u64,
                self.count.as_ptr().expose_provenance() as u64,
            ]
        }

        fn set(&self, at: usize, value: u64) {
            self.words[at / 8].store(value, SeqCst);
        }

        fn strong(&self) -> u32 {
            self.count[0].load(SeqCst)
        }

        /// Um componente que mostra `window`, e a segura.
        fn showing(window: &Object) -> Self {
            let o = Self::new();
            let [object, count] = window.pair();
            o.set(SHOWN, object);
            o.set(SHOWN + 8, count);
            // Onde a função de mentira acha o verdadeiro: a cópia leva isto junto.
            o.set(0x20, o.pair()[0]);
            o
        }
    }

    unsafe fn word(object: u64, at: usize) -> &'static AtomicU64 {
        // SAFETY: só os testes chamam, com objetos vivos ou a cópia.
        unsafe { AtomicU64::from_ptr(std::ptr::with_exposed_provenance_mut(object as usize + at)) }
    }

    unsafe fn count(at: u64) -> &'static AtomicU32 {
        // SAFETY: idem.
        unsafe { AtomicU32::from_ptr(std::ptr::with_exposed_provenance_mut(at as usize)) }
    }

    /// Como 0x1A2D830.
    unsafe extern "system" fn shown(from: *const c_void, out: *mut [u64; 2]) -> *mut [u64; 2] {
        // SAFETY: idem.
        unsafe {
            let window = word(from.expose_provenance() as u64, SHOWN).load(SeqCst);
            *out = [0; 2];
            if window != 0 {
                let own = word(window, 0x10).load(SeqCst);
                if count(own).load(SeqCst) != 0 {
                    count(own).fetch_add(1, SeqCst);
                    *out = [window, own];
                }
            }
        }
        out
    }

    unsafe extern "system" fn release(pair: *mut [u64; 2]) {
        // SAFETY: idem.
        unsafe {
            if (*pair)[1] != 0 {
                count((*pair)[1]).fetch_sub(1, SeqCst);
            }
        }
    }

    /// O final das duas funções do jogo: relê o que o componente mostra e usa sem conferir.
    unsafe fn answer(component: *const [u64; 2], out: *mut Answer) -> u8 {
        // SAFETY: idem.
        unsafe {
            let window = word((*component)[0], SHOWN).load(SeqCst);
            let dead = window == 0 || count(word(window, 0x10).load(SeqCst)).load(SeqCst) == 0;
            (*out).at = if dead { [CRASH; 2] } else { [960.0, 480.0] };
        }
        1
    }

    unsafe extern "system" fn still(
        _: *const c_void,
        component: *const [u64; 2],
        _: *const Ray,
        out: *mut Answer,
        _: *mut bool,
    ) -> u8 {
        // SAFETY: idem.
        unsafe { answer(component, out) }
    }

    /// No meio da conta, outra thread desmonta a tela: zera o campo do componente verdadeiro e solta o objeto.
    unsafe extern "system" fn torn(
        _: *const c_void,
        component: *const [u64; 2],
        _: *const Ray,
        out: *mut Answer,
        _: *mut bool,
    ) -> u8 {
        // SAFETY: idem.
        unsafe {
            let real = word((*component)[0], 0x20).load(SeqCst);
            word(real, SHOWN).store(0, SeqCst);
            let own = word(real, SHOWN + 8).swap(0, SeqCst);
            if own != 0 {
                count(own).fetch_sub(1, SeqCst);
            }
            answer(component, out)
        }
    }

    unsafe extern "system" fn miss(
        _: *const c_void,
        _: *const [u64; 2],
        _: *const Ray,
        _: *mut Answer,
        _: *mut bool,
    ) -> u8 {
        0
    }

    /// A mesma situação com cada uma das duas funções.
    fn pickers(f: F) -> [Picker; 2] {
        [(f, miss as F), (miss as F, f)].map(|(mesh, plane)| {
            Picker::new(Calls {
                mesh,
                plane,
                shown,
                release,
            })
        })
    }

    fn pick(picker: &mut Picker, component: [u64; 2]) -> Option<[f32; 2]> {
        // SAFETY: um componente de mentira, vivo.
        unsafe { picker.hold(component) }?.pick(&RAY)
    }

    #[test]
    fn tela_montada_responde_e_as_referencias_sao_soltas() {
        for mut picker in pickers(still) {
            let window = Object::new();
            let component = Object::showing(&window);
            assert_eq!(pick(&mut picker, component.pair()), Some([960.0, 480.0]));
            assert_eq!((window.strong(), component.strong()), (1, 1));
        }
    }

    #[test]
    fn tela_ja_desmontada_nao_tem_ponto() {
        for mut picker in pickers(still) {
            let window = Object::new();
            let component = Object::showing(&window);
            // Ninguém mais segura o que ela mostra.
            window.count[0].store(0, SeqCst);
            assert_eq!(pick(&mut picker, component.pair()), None);
            assert_eq!((window.strong(), component.strong()), (0, 1));
            // O campo vazio: foi assim que o jogo caiu.
            component.set(SHOWN, 0);
            component.set(SHOWN + 8, 0);
            assert_eq!(pick(&mut picker, component.pair()), None);
            assert_eq!(component.strong(), 1);
            // O próprio componente já solto.
            component.count[0].store(0, SeqCst);
            assert_eq!(pick(&mut picker, component.pair()), None);
            assert_eq!(component.strong(), 0);
            assert_eq!(pick(&mut picker, [0; 2]), None);
        }
    }

    #[test]
    fn tela_desmontada_no_meio_da_conta_nao_derruba() {
        for mut picker in pickers(torn) {
            let window = Object::new();
            let component = Object::showing(&window);
            // SAFETY: um componente de mentira, vivo.
            let mut face = unsafe { picker.hold(component.pair()) }.unwrap();
            for _ in 0..3 {
                assert_eq!(face.pick(&RAY), Some([960.0, 480.0]));
            }
            drop(face);
            assert_eq!((window.strong(), component.strong()), (0, 1));
            assert_eq!(pick(&mut picker, component.pair()), None);
        }
    }
}

//! Um valor num tipo do jogo, criado, copiado e destruído pelas funções do próprio tipo.

use std::ffi::c_void;
use std::fmt;
use std::marker::PhantomData;

use mb_cyberpunk_rtti::memory::{Memory, ProcessMemory};
use mb_cyberpunk_rtti::names::cname;

/// Funções virtuais de um tipo (deslocamento na tabela).
const NAME: usize = 0x08;
const SIZE: usize = 0x10;
const ALIGNMENT: usize = 0x18;
const KIND: usize = 0x20;
const CONSTRUCT: usize = 0x38;
const DESTRUCT: usize = 0x40;
const ASSIGN: usize = 0x50;
/// Só nos vetores: o tipo de cada item.
const INNER: usize = 0xC0;
/// Só nos vetores: `(vetor, quantidade) -> bool`.
const RESIZE: usize = 0x108;

pub const CLASS: u8 = 2;
pub const ENUM: u8 = 5;
pub const ARRAY: u8 = 3;
pub const HANDLE: u8 = 9;
pub const WEAK: u8 = 10;
pub const BITS: u8 = 13;
pub const SCRIPT_REF: u8 = 15;

/// Maior valor que faz sentido passar numa chamada.
const MAX_SIZE: u32 = 0x4000;
/// Um texto do motor maior que isto está fora do lugar.
const MAX_TEXT: u32 = 64 * 1024;
/// Mais itens que isto num vetor devolvido é sinal de leitura errada.
const MAX_ITEMS: u32 = 16 * 1024;

/// Um tipo registrado do jogo. Vive até o jogo fechar.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Type(pub(crate) u64);

impl Type {
    /// # Safety
    /// A função em `slot` tem a assinatura `F`.
    unsafe fn method<F: Copy>(self, slot: usize) -> F {
        const { assert!(size_of::<F>() == 8) };
        let table: *const usize = std::ptr::with_exposed_provenance(self.0 as usize);
        // SAFETY: `self` é um tipo registrado, e a tabela dele tem mais de 0x100 bytes.
        unsafe {
            let functions = std::ptr::with_exposed_provenance::<F>(table.read());
            functions.byte_add(slot).read()
        }
    }

    fn this(self) -> *const c_void {
        std::ptr::with_exposed_provenance(self.0 as usize)
    }

    /// `CName` do tipo.
    pub fn name(self) -> u64 {
        type F = unsafe extern "system" fn(*const c_void, *mut u64) -> *mut u64;
        let mut out = 0;
        // SAFETY: devolve um `CName` pelo ponteiro escondido.
        unsafe { self.method::<F>(NAME)(self.this(), &mut out) };
        out
    }

    fn number(self, slot: usize) -> u32 {
        type F = unsafe extern "system" fn(*const c_void) -> u32;
        // SAFETY: os três usos (tamanho, alinhamento e espécie) não recebem nada e devolvem um número.
        unsafe { self.method::<F>(slot)(self.this()) }
    }

    pub fn size(self) -> u32 {
        self.number(SIZE)
    }

    pub fn alignment(self) -> u32 {
        self.number(ALIGNMENT)
    }

    pub fn kind(self) -> u8 {
        self.number(KIND) as u8
    }

    pub fn is(self, name: &str) -> bool {
        self.name() == cname(name)
    }
}

/// Um valor nosso, no formato do jogo. Uma referência segura o objeto enquanto existir.
///
/// Só vale na thread do jogo: destruir um valor pode rodar código dele.
pub struct Held {
    ty: Type,
    /// O motor alinha a 16 no máximo. Nunca muda de tamanho.
    memory: Box<[u128]>,
    not_send: PhantomData<*const ()>,
}

impl Held {
    /// Um valor vazio do tipo.
    pub fn new(ty: Type) -> Result<Held, String> {
        type F = unsafe extern "system" fn(*const c_void, *mut c_void);
        let size = ty.size();
        if size == 0 || size > MAX_SIZE || ty.alignment() > 16 {
            return Err(format!("tipo de tamanho fora do comum: {size} bytes"));
        }
        let mut held = Held {
            ty,
            memory: vec![0; (size as usize).div_ceil(16)].into(),
            not_send: PhantomData,
        };
        // SAFETY: memória zerada, do tamanho e alinhamento do tipo.
        unsafe { ty.method::<F>(CONSTRUCT)(ty.this(), held.at()) };
        Ok(held)
    }

    /// Uma cópia do valor que está em `from`.
    ///
    /// # Safety
    /// `from` é um valor vivo deste tipo.
    pub unsafe fn copy(ty: Type, from: *const c_void) -> Result<Held, String> {
        let mut held = Held::new(ty)?;
        // SAFETY: os dois são valores do tipo.
        unsafe { assign(ty, held.at(), from) };
        Ok(held)
    }

    pub fn ty(&self) -> Type {
        self.ty
    }

    pub fn at(&mut self) -> *mut c_void {
        self.memory.as_mut_ptr().cast()
    }

    pub fn as_ptr(&self) -> *const c_void {
        self.memory.as_ptr().cast()
    }

    /// Os bytes do valor.
    pub fn bytes(&self) -> &[u8] {
        // SAFETY: a memória é nossa, toda iniciada, e cabe o tamanho do tipo.
        unsafe { std::slice::from_raw_parts(self.as_ptr().cast(), self.ty.size() as usize) }
    }

    pub(crate) fn write(&mut self, bytes: &[u8]) {
        let n = bytes.len().min(self.ty.size() as usize);
        // SAFETY: cabe na nossa memória.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.at().cast(), n) };
    }

    fn word(&self, i: usize) -> u64 {
        let part = self.bytes().get(i * 8..).unwrap_or_default();
        let mut wide = [0; 8];
        let n = part.len().min(8);
        wide[..n].copy_from_slice(&part[..n]);
        u64::from_le_bytes(wide)
    }

    /// Número inteiro, verdadeiro/falso, enumeração ou identificador.
    pub fn int(&self) -> i64 {
        let v = self.word(0).cast_signed();
        let unused = 64 - 8 * self.bytes().len().min(8) as u32;
        let signed = matches!(self.ty.kind(), ENUM)
            || ["Int8", "Int16", "Int32"].iter().any(|t| self.ty.is(t));
        if signed { v << unused >> unused } else { v }
    }

    pub fn id(&self) -> u64 {
        self.word(0)
    }

    pub fn is_true(&self) -> bool {
        self.bytes()[0] != 0
    }

    pub fn float(&self) -> f64 {
        if self.ty.is("Double") {
            f64::from_bits(self.word(0))
        } else {
            f32::from_bits(self.word(0) as u32).into()
        }
    }

    /// Os números de um `Vector3`, `Vector4`, `Quaternion` ou `EulerAngles`.
    pub fn floats(&self) -> Vec<f32> {
        self.bytes()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect()
    }

    /// O objeto de uma referência, se ainda existir.
    pub fn object(&self) -> Option<u64> {
        if !matches!(self.ty.kind(), HANDLE | WEAK) {
            return None;
        }
        let (object, count) = (self.word(0), self.word(1));
        let alive = object != 0 && ProcessMemory.u32(count).is_some_and(|strong| strong != 0);
        alive.then_some(object)
    }

    /// O tipo dos itens, se isto for um vetor.
    fn inner(&self) -> Option<Type> {
        type F = unsafe extern "system" fn(*const c_void) -> *const c_void;
        if self.ty.kind() != ARRAY {
            return None;
        }
        // SAFETY: só os vetores têm esta função, e a espécie foi conferida.
        let inner = unsafe { self.ty.method::<F>(INNER)(self.ty.this()) };
        Some(Type(inner.expose_provenance() as u64))
    }

    /// Deixa o vetor com `count` itens, os novos vazios. Devolve o tipo e o endereço de cada um, bons até o vetor mudar.
    pub(crate) fn resize(&mut self, count: u32) -> Option<(Type, Vec<*mut c_void>)> {
        type F = unsafe extern "system" fn(*const c_void, *mut c_void, u32) -> bool;
        let inner = self.inner().filter(|_| count <= MAX_ITEMS)?;
        // SAFETY: a função dos vetores que muda a quantidade, num vetor nosso.
        unsafe { self.ty.method::<F>(RESIZE)(self.ty.this(), self.at(), count) };
        let first: *mut c_void = std::ptr::with_exposed_provenance_mut(self.word(0) as usize);
        if (self.word(1) >> 32) as u32 != count || count > 0 && first.is_null() {
            return None;
        }
        let size = inner.size() as usize;
        // SAFETY: o motor acabou de criar `count` itens, um atrás do outro.
        let slots = (0..count as usize).map(|i| unsafe { first.byte_add(i * size) });
        Some((inner, slots.collect()))
    }

    /// O valor dentro de um `Variant`, copiado. `None` = vazio, ou não é um.
    pub fn inside(&self) -> Option<Held> {
        const INLINE: u64 = 1;
        const FLAGS: u64 = 7;
        if !self.ty.is("Variant") || self.bytes().len() != 0x18 {
            return None;
        }
        let ty = Type(self.word(0) & !FLAGS);
        if ty.0 == 0 {
            return None;
        }
        let from: *const c_void = if self.word(0) & INLINE != 0 {
            // SAFETY: os 16 bytes depois do tipo são o valor.
            unsafe { self.as_ptr().byte_add(8) }
        } else {
            std::ptr::with_exposed_provenance(self.word(1) as usize)
        };
        if from.is_null() {
            return None;
        }
        // SAFETY: o `Variant` guarda um valor vivo do tipo que ele diz, e vive durante a cópia.
        unsafe { Held::copy(ty, from) }.ok()
    }

    /// Os itens de um vetor, copiados.
    pub fn items(&self) -> Vec<Held> {
        let count = (self.word(1) >> 32) as u32;
        let Some(inner) = self.inner().filter(|_| count <= MAX_ITEMS) else {
            return Vec::new();
        };
        let first: *const c_void = std::ptr::with_exposed_provenance(self.word(0) as usize);
        let size = inner.size() as usize;
        (0..count as usize)
            // SAFETY: `count` valores vivos do tipo, um atrás do outro, enquanto o vetor existir.
            .filter_map(|i| unsafe { Held::copy(inner, first.byte_add(i * size)) }.ok())
            .collect()
    }

    /// O texto de um `String`.
    pub fn text(&self) -> Option<String> {
        if !self.ty.is("String") {
            return None;
        }
        let b = self.bytes();
        let length = u32::from_le_bytes(b[0x14..0x18].try_into().ok()?);
        let (far, length) = (length >= 0x4000_0000, length & 0x3FFF_FFFF);
        if length > MAX_TEXT {
            return None;
        }
        let bytes = if far {
            ProcessMemory.block(self.word(0), length as usize)?
        } else {
            b.get(..length as usize)?.to_vec()
        };
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }
}

/// `to = from`, pelas regras do tipo.
///
/// # Safety
/// Os dois são valores vivos do tipo.
pub(crate) unsafe fn assign(ty: Type, to: *mut c_void, from: *const c_void) {
    type F = unsafe extern "system" fn(*const c_void, *mut c_void, *const c_void);
    // SAFETY: contrato desta função.
    unsafe { ty.method::<F>(ASSIGN)(ty.this(), to, from) }
}

impl Drop for Held {
    fn drop(&mut self) {
        type F = unsafe extern "system" fn(*const c_void, *mut c_void);
        // SAFETY: criado por `new`, e destruído uma vez só.
        unsafe { self.ty.method::<F>(DESTRUCT)(self.ty.this(), self.at()) }
    }
}

impl fmt::Debug for Held {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Held({:x?})", self.bytes())
    }
}

//! Dentro da thread do jogo: achar objetos, ler e escrever propriedades e chamar funções.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::iter::Peekable;
use std::rc::Rc;

use mb_cyberpunk_rtti::game::{Check, Game};
use mb_cyberpunk_rtti::memory::{Memory, ProcessMemory, module_base};
use mb_cyberpunk_rtti::names::cname;
use mb_cyberpunk_rtti::rtti::{Array, Property, Rtti};

use crate::layout::Layout;
use crate::value::{ARRAY, BITS, CLASS, ENUM, HANDLE, Held, SCRIPT_REF, Type, WEAK, assign};

/// Funções virtuais do sistema de tipos.
const GET_TYPE: usize = 0x00;
const GET_FUNCTION: usize = 0x30;
const GET_CLASS_BY_SCRIPT_NAME: usize = 0x108;

const NATIVE: u32 = 1;
const STATIC: u32 = 1 << 1;
const OUT: u64 = 1 << 9;
const OPTIONAL: u64 = 1 << 10;
const MAX_PARENTS: usize = 32;
/// O motor reserva 256 bytes para a lista de parâmetros: 17 por parâmetro e 1 no fim.
const MAX_ARGS: usize = 15;

/// Um valor a passar. O tipo final é o que a função pede.
#[derive(Debug, Clone, Copy)]
pub enum Arg<'a> {
    Bool(bool),
    Int(i64),
    Float(f64),
    /// `CName`, `TweakDBID` ou `EntityID` já pronto.
    Id(u64),
    /// Texto: vira `String`, `CName` ou o item de uma enumeração, conforme a função.
    Text(&'a str),
    /// Um objeto vivo do jogo; 0 = nenhum.
    Object(u64),
    Held(&'a Held),
    /// Um parâmetro de saída que já entra com este valor. Sem isto, ele entra vazio.
    Filled(&'a Held),
}

/// O que uma função devolveu.
#[derive(Debug, Default)]
pub struct Reply {
    pub value: Option<Held>,
    /// Os parâmetros de saída, na ordem.
    pub outs: Vec<Held>,
    /// Os parâmetros por referência (`script_ref:`), na ordem, como a função os deixou.
    pub references: Vec<Held>,
}

impl Reply {
    /// O valor devolvido, para quem sabe que há um.
    pub fn value(self) -> Result<Held, String> {
        self.value.ok_or("a função não devolve nada".into())
    }
}

/// Uma função do jogo, já lida. Não muda depois de registrada.
#[derive(Debug, Clone)]
struct Function {
    at: u64,
    flags: u32,
    returns: Option<Type>,
    params: Vec<Param>,
}

#[derive(Debug, Clone, Copy)]
struct Param {
    ty: Type,
    out: bool,
    optional: bool,
    /// O jogo em andamento: preenchido por nós.
    game: bool,
}

impl Function {
    fn accepts(&self, args: &[Arg]) -> bool {
        let mut args = args.iter().peekable();
        let ok = self.params.iter().filter(|p| !p.game).all(|p| {
            if p.out {
                filled(&mut args).is_none_or(|h| h.ty() == p.ty)
            } else {
                args.next().map_or(p.optional, |a| fits(a, p.ty))
            }
        });
        ok && args.next().is_none()
    }
}

/// O valor com que o próximo parâmetro de saída entra, se quem chama deu um.
fn filled<'a>(args: &mut Peekable<std::slice::Iter<'_, Arg<'a>>>) -> Option<&'a Held> {
    let next = args.next_if(|a| matches!(a, Arg::Filled(_)))?;
    match next {
        Arg::Filled(h) => Some(*h),
        _ => None,
    }
}

/// O valor serve para o tipo?
fn fits(arg: &Arg, ty: Type) -> bool {
    let kind = ty.kind();
    if kind == SCRIPT_REF {
        return true; // o tipo de dentro é conferido ao montar
    }
    let one_of = |names: &[&str]| names.iter().any(|n| ty.is(n));
    match arg {
        Arg::Bool(_) => ty.is("Bool"),
        Arg::Int(_) => {
            matches!(kind, ENUM | BITS) || one_of(INTEGERS) || one_of(&["Float", "Double"])
        }
        Arg::Float(_) => one_of(&["Float", "Double"]),
        Arg::Id(_) => one_of(IDS),
        Arg::Text(_) => kind == ENUM || one_of(&["String", "CName"]),
        Arg::Object(_) => matches!(kind, HANDLE | WEAK),
        Arg::Held(h) => {
            let refs = |k| matches!(k, HANDLE | WEAK);
            h.ty() == ty || refs(kind) && refs(h.ty().kind())
        }
        Arg::Filled(_) => false,
    }
}

const INTEGERS: &[&str] = &[
    "Int8", "Uint8", "Int16", "Uint16", "Int32", "Uint32", "Int64", "Uint64",
];
const IDS: &[&str] = &[
    "CName",
    "TweakDBID",
    "entEntityID",
    "Uint64",
    "gamedataTDBIDType",
    "CRUID",
];

#[repr(C)]
struct StackValue {
    ty: *const c_void,
    value: *mut c_void,
}

/// Opcional que ninguém informou.
const ABSENT: StackValue = StackValue {
    ty: std::ptr::null(),
    value: std::ptr::null_mut(),
};

/// Escreve os parâmetros de uma função nativa como o motor os lê. É a função dele (`0x3588A0`), mais o "nada" (0) no lugar
/// de cada opcional não informado, como nos scripts do jogo. Sem ele, a função lê o fim da lista como parâmetro e o jogo cai.
unsafe extern "system" fn write_params(stack: *const Stack, mut to: *mut u8) {
    // SAFETY: o motor passa a pilha montada em `execute` e 256 bytes livres; `MAX_ARGS` cabe neles.
    unsafe {
        for i in 0..(*stack).count as usize {
            let arg = &*(*stack).args.add(i);
            if arg.ty.is_null() {
                to.write(0);
                to = to.add(1);
                continue;
            }
            to.write(0x1B);
            to.add(1).cast::<*const c_void>().write_unaligned(arg.ty);
            to.add(9).cast::<*mut c_void>().write_unaligned(arg.value);
            to = to.add(17);
        }
        to.write(0x26);
    }
}

/// A pilha de uma chamada feita por código nativo.
#[repr(C)]
struct Stack {
    vtable: *const c_void,
    unknown8: u64,
    unknown10: *mut c_void,
    context: *mut c_void,
    context_again: *mut c_void,
    scriptable: *const c_void,
    args: *mut StackValue,
    count: u32,
    result: *mut StackValue,
    rest: [u64; 2],
}
const _: () = assert!(size_of::<Stack>() == 0x58);

/// O jogo em andamento, como os scripts o passam.
#[repr(C)]
struct ScriptGame {
    instance: u64,
    valid: u8,
    zero: u64,
}

type Found = HashMap<(u64, u64), Rc<[Function]>>;

pub struct Inside {
    base: u64,
    layout: &'static Layout,
    game: Game<ProcessMemory>,
    scriptable: u64,
    /// (classe, nome) → funções com esse nome, da classe para cima.
    functions: RefCell<Found>,
    /// Tipos por nome, funções globais por nome e a referência de cada classe: não mudam com o jogo aberto.
    types: RefCell<HashMap<u64, Type>>,
    globals: RefCell<HashMap<u64, Rc<Function>>>,
    handles: RefCell<HashMap<u64, Type>>,
    /// A partida e o jogador deste quadro. `None` = ainda não perguntou.
    instance: Cell<Option<u64>>,
    player: Cell<Option<Option<u64>>>,
}

fn pointer(at: u64) -> *mut c_void {
    std::ptr::with_exposed_provenance_mut(at as usize)
}

impl Inside {
    /// Em erro, o motivo: quase sempre porque o jogo ainda está abrindo.
    pub(crate) fn open(layout: &'static Layout) -> Result<Inside, String> {
        let base = module_base();
        let rtti = Rtti::open(ProcessMemory, base, layout.game)?.ok_or("o jogo está abrindo")?;
        let mut game = Game::new(rtti, layout.game);
        match game.check() {
            Check::Ready => {}
            Check::Waiting(why) => return Err(why.into()),
            Check::Mismatch(why) => return Err(why),
        }
        let scriptable = game
            .rtti
            .type_by_name("IScriptable")
            .ok_or("sem o tipo IScriptable")?;
        Ok(Inside {
            base,
            layout,
            game,
            scriptable,
            functions: RefCell::default(),
            types: RefCell::default(),
            globals: RefCell::default(),
            handles: RefCell::default(),
            instance: Cell::default(),
            player: Cell::default(),
        })
    }

    pub fn game(&self) -> &Game<ProcessMemory> {
        &self.game
    }

    /// Começa outro quadro: a partida e o jogador podem ter mudado.
    pub(crate) fn new_frame(&self) {
        self.instance.set(None);
        self.player.set(None);
    }

    /// A partida em andamento.
    fn instance(&self) -> Option<u64> {
        if let Some(i) = self.instance.get() {
            return Some(i);
        }
        let now = self.game.instance();
        self.instance.set(now);
        now
    }

    /// O jogador, se houver uma partida.
    pub fn player(&self) -> Option<u64> {
        if let Some(p) = self.player.get() {
            return p;
        }
        let now = self.game.player(false).map(|p| p.entity.addr);
        self.player.set(Some(now));
        now
    }

    /// Função virtual do sistema de tipos que recebe um nome e devolve um endereço.
    fn lookup(&self, slot: usize, name: &str) -> Option<u64> {
        type F = unsafe extern "system" fn(*const c_void, u64) -> *const c_void;
        let system = self.base + u64::from(self.layout.game.type_system);
        let function = ProcessMemory.ptr(ProcessMemory.u64(system)? + slot as u64)?;
        // SAFETY: `Rtti::open` conferiu a tabela do sistema de tipos, e estas funções dela têm esta assinatura.
        let found = unsafe {
            let f: F = std::mem::transmute::<usize, F>(function as usize);
            f(pointer(system), cname(name))
        };
        Some(found.expose_provenance() as u64).filter(|p| *p != 0)
    }

    /// Qualquer tipo pelo nome do motor ou, para uma classe, pelo dos scripts. Aceita compostos (`handle:entEntity`).
    pub fn ty(&self, name: &str) -> Option<Type> {
        let key = cname(name);
        if let Some(ty) = self.types.borrow().get(&key) {
            return Some(*ty);
        }
        let ty = self
            .lookup(GET_TYPE, name)
            .or_else(|| self.lookup(GET_CLASS_BY_SCRIPT_NAME, name))
            .map(Type)?;
        self.types.borrow_mut().insert(key, ty);
        Some(ty)
    }

    fn class(&self, name: &str) -> Result<u64, String> {
        self.ty(name)
            .filter(|t| t.kind() == CLASS)
            .map(|t| t.0)
            .ok_or_else(|| format!("o jogo não tem a classe {name}"))
    }

    /// Um sistema da partida pela classe (`gameTransactionSystem`).
    pub fn system(&self, class: &str) -> Result<u64, String> {
        let instance = self.instance().ok_or("nenhuma partida em andamento")?;
        self.game
            .system_of(instance, self.class(class)?)
            .ok_or_else(|| format!("a partida não tem o sistema {class}"))
    }

    /// Nome da classe de um objeto.
    pub fn class_name(&self, object: u64) -> Option<String> {
        let class = self.game.rtti.class_of(object)?;
        self.game.rtti.class(class).map(|c| c.name.clone())
    }

    /// Uma referência forte a um objeto vivo: ele não some enquanto ela existir.
    pub fn hold(&self, object: u64) -> Result<Held, String> {
        self.hold_as(object, ProcessMemory.ptr(object + 8) == Some(object))
    }

    /// `counted` = o objeto conta referências.
    fn hold_as(&self, object: u64, counted: bool) -> Result<Held, String> {
        const NOT_ONE: &str = "isto não é um objeto do jogo";
        let of = self.game.rtti.class_of(object).ok_or(NOT_ONE)?;
        let known = self.handles.borrow().get(&of).copied();
        if let Some(ty) = known {
            return self.refer(object, ty);
        }
        let class = self.game.rtti.class(of).ok_or(NOT_ONE)?;
        // Nem toda classe do motor tem a sua (`gameUniqueItemData`): a de uma mãe serve, se o objeto conta referências.
        let own = self.ty(&format!("handle:{}", class.name));
        if let Some(ty) = own {
            self.handles.borrow_mut().insert(of, ty);
        }
        let ty = own
            .or_else(|| {
                let names = self.game.rtti.lineage(of);
                let ty = names.iter().find_map(|n| self.ty(&format!("handle:{n}")));
                ty.filter(|_| counted)
            })
            .ok_or_else(|| format!("sem referência para {}", class.name))?;
        self.refer(object, ty)
    }

    /// `ty` é o tipo da referência da classe do objeto.
    fn refer(&self, object: u64, ty: Type) -> Result<Held, String> {
        type F = unsafe extern "system" fn(*mut c_void, *mut c_void) -> *mut c_void;
        let mut held = Held::new(ty)?;
        let at = (self.base + u64::from(self.layout.hold.rva)) as usize;
        // SAFETY: função conferida byte a byte; escreve a referência no lugar vazio, e o objeto está vivo.
        unsafe { std::mem::transmute::<usize, F>(at)(held.at(), pointer(object)) };
        Ok(held)
    }

    /// Um objeto novo de uma classe de script ou do motor (`AIMoveToCommand`), com os valores padrão. Some quando a última
    /// referência a ele acabar.
    pub fn create(&self, class: &str) -> Result<Held, String> {
        type F = unsafe extern "system" fn(*const c_void, u32, bool) -> *mut c_void;
        let ty = self.class(class)?;
        // Só estes têm contador próprio, e uma estrutura não é objeto.
        let parent = |c: &u64| ProcessMemory.ptr(*c + 0x10);
        let scriptable = std::iter::successors(Some(ty), parent)
            .take(MAX_PARENTS)
            .any(|c| c == self.scriptable);
        if !scriptable {
            return Err(format!("{class} não é uma classe de objeto"));
        }
        let at = (self.base + u64::from(self.layout.create.rva)) as usize;
        // SAFETY: função conferida byte a byte, na thread do jogo; a classe é um `IScriptable` registrado. Abstrata = nulo.
        let object =
            unsafe { std::mem::transmute::<usize, F>(at)(pointer(ty), Type(ty).size(), true) };
        match object.expose_provenance() as u64 {
            0 => Err(format!("o jogo não cria objetos de {class}")),
            // Conta, porque é um `IScriptable`; o contador só nasce com a primeira referência.
            object => self.hold_as(object, true),
        }
    }

    /// Um vetor (`array:CRUID`) com cópias dos valores dados.
    pub fn list(&self, inner: &str, items: &[Arg]) -> Result<Held, String> {
        let name = format!("array:{inner}");
        let ty = self.ty(&name).filter(|t| t.kind() == ARRAY);
        let ty = ty.ok_or_else(|| format!("o jogo não tem o tipo {name}"))?;
        let mut held = Held::new(ty)?;
        let (inner, slots) = held
            .resize(items.len() as u32)
            .ok_or_else(|| format!("não consegui criar o vetor {name}"))?;
        for (slot, item) in slots.into_iter().zip(items) {
            let new = self.make(inner, item)?;
            // SAFETY: `slot` é um item vivo do vetor, do mesmo tipo de `new`.
            unsafe { assign(inner, slot, new.as_ptr()) };
        }
        Ok(held)
    }

    /// Um `Variant` com uma cópia do valor. Os de até 16 bytes ficam dentro dele; os maiores, em memória do jogo.
    pub fn variant(&self, value: &Held) -> Result<Held, String> {
        const INLINE: u64 = 1;
        let ty = value.ty();
        let mut held = Held::new(self.ty("Variant").ok_or("sem o tipo Variant")?)?;
        if held.bytes().len() != 0x18 {
            return Err("o Variant do jogo mudou de formato".into());
        }
        if ty.size() > 16 || ty.alignment() > 8 {
            // Um grande é {tipo, endereço do valor}. Este empresta o nosso, só para o jogo copiar: a cópia é ele quem reserva,
            // e quem solta. O emprestado não é um `Held`, então ninguém o destrói.
            let lent = [ty.0, value.as_ptr().expose_provenance() as u64, 0];
            // SAFETY: os dois têm o formato do `Variant`, e `value` vive durante a cópia.
            unsafe { assign(held.ty(), held.at(), lent.as_ptr().cast()) };
            let copied = held.inside().is_some_and(|v| v.ty() == ty);
            return copied.then_some(held).ok_or_else(|| {
                format!("o jogo não copiou {} para um Variant", self.type_name(ty))
            });
        }
        // SAFETY: um `Variant` vazio é {tipo | 1, valor de até 16 bytes}, zerado: um valor vazio destes tipos também é.
        // Ao ser destruído, ele destrói o valor pelo tipo.
        unsafe {
            held.at().cast::<u64>().write(ty.0 | INLINE);
            assign(ty, held.at().byte_add(8), value.as_ptr());
        }
        Ok(held)
    }

    /// Um valor no tipo pedido.
    pub fn make(&self, ty: Type, arg: &Arg) -> Result<Held, String> {
        if !fits(arg, ty) || ty.kind() == SCRIPT_REF {
            return Err(format!("{} não aceita {arg:?}", self.type_name(ty)));
        }
        let mut held = Held::new(ty)?;
        match *arg {
            Arg::Bool(b) => held.write(&[b.into()]),
            Arg::Int(i) if ty.is("Float") => held.write(&(i as f32).to_le_bytes()),
            Arg::Int(i) if ty.is("Double") => held.write(&(i as f64).to_le_bytes()),
            Arg::Int(i) => held.write(&i.to_le_bytes()),
            Arg::Float(v) if ty.is("Float") => held.write(&(v as f32).to_le_bytes()),
            Arg::Float(v) => held.write(&v.to_le_bytes()),
            Arg::Id(id) => held.write(&id.to_le_bytes()),
            Arg::Text(t) if ty.is("CName") => held.write(&cname(t).to_le_bytes()),
            Arg::Text(t) if ty.kind() == ENUM => {
                let items = self.game.rtti.enum_items(ty.0).unwrap_or_default();
                let (_, v) = items
                    .iter()
                    .find(|(n, _)| n == t)
                    .ok_or_else(|| format!("{} não tem {t}", self.type_name(ty)))?;
                held.write(&v.to_le_bytes());
            }
            Arg::Text(t) => self.write_text(&mut held, t)?,
            Arg::Object(0) => {}
            Arg::Object(o) => {
                let strong = self.hold(o)?;
                self.share(&mut held, &strong);
            }
            Arg::Held(h) if h.ty() == ty => {
                // SAFETY: mesmo tipo, os dois vivos.
                unsafe { assign(ty, held.at(), h.as_ptr()) };
            }
            Arg::Held(h) | Arg::Filled(h) => self.share(&mut held, h),
        }
        Ok(held)
    }

    /// Copia uma referência entre tipos diferentes: forte para fraca, classe filha para classe mãe.
    fn share(&self, to: &mut Held, from: &Held) {
        let ty = to.ty();
        if from.object().is_some() {
            // SAFETY: toda referência é {objeto, contador}; quem copia só soma no contador do tipo de destino.
            unsafe { assign(ty, to.at(), from.as_ptr()) };
        }
    }

    fn write_text(&self, held: &mut Held, text: &str) -> Result<(), String> {
        type F = unsafe extern "system" fn(*mut c_void, *const u8) -> *mut c_void;
        let bytes = std::ffi::CString::new(text).map_err(|_| "o texto tem um byte zero no meio")?;
        let mut new = [0u64; 4];
        let at = (self.base + u64::from(self.layout.text.rva)) as usize;
        let ty = held.ty();
        // SAFETY: função conferida; cria o texto em `new`, zerado como o motor faz. A cópia fica com `held`; o de `new` é
        // devolvido pelo próprio tipo.
        unsafe {
            std::mem::transmute::<usize, F>(at)(new.as_mut_ptr().cast(), bytes.as_ptr().cast());
            // `held` está vazio e não tem nada a soltar: passa a ser o dono dos mesmos bytes.
            std::ptr::copy_nonoverlapping(
                new.as_ptr().cast::<u8>(),
                held.at().cast(),
                (ty.size() as usize).min(size_of_val(&new)),
            );
        }
        Ok(())
    }

    /// Nome de um tipo, para mensagens.
    /// O nome do item de uma enumeração (`Wea_Katana`).
    pub fn enum_name(&self, value: &Held) -> Option<String> {
        let ty = value.ty();
        let items = self
            .game
            .rtti
            .enum_items(ty.0)
            .filter(|_| ty.kind() == ENUM)?;
        let mut found = items.into_iter().filter(|(_, n)| *n == value.int());
        found.next().map(|(name, _)| name)
    }

    pub fn type_name(&self, ty: Type) -> String {
        self.game
            .rtti
            .name(ty.name())
            .unwrap_or_else(|| "tipo sem nome".into())
    }

    // ---- propriedades

    fn property(&self, object: u64, name: &str) -> Result<(Property, *mut c_void), String> {
        let rtti = &self.game.rtti;
        let class = rtti
            .class_of(object)
            .ok_or("isto não é um objeto do jogo")?;
        let p = rtti
            .property(class, name)
            .ok_or_else(|| format!("{} não tem {name}", self.type_name(Type(class))))?;
        let at = p
            .address(&ProcessMemory, object)
            .ok_or_else(|| format!("{name} ainda não foi criada"))?;
        Ok((p, pointer(at)))
    }

    /// Lê uma propriedade.
    pub fn get(&self, object: u64, name: &str) -> Result<Held, String> {
        let (p, at) = self.property(object, name)?;
        // SAFETY: o registro de tipos diz que ali há um valor deste tipo, num objeto vivo.
        unsafe { Held::copy(Type(p.type_addr), at) }
    }

    /// Escreve uma propriedade.
    pub fn set(&self, object: u64, name: &str, value: &Arg) -> Result<(), String> {
        let (p, at) = self.property(object, name)?;
        let ty = Type(p.type_addr);
        let new = self.make(ty, value)?;
        // SAFETY: como em `get`; `new` é do mesmo tipo.
        unsafe { assign(ty, at, new.as_ptr()) };
        Ok(())
    }

    /// Um valor de estrutura (`Vector4`, `WorldPosition`) com os campos dados.
    pub fn structure(&self, class: &str, fields: &[(&str, Arg)]) -> Result<Held, String> {
        let ty = Type(self.class(class)?);
        let mut held = Held::new(ty)?;
        for (name, value) in fields {
            let p = self
                .game
                .rtti
                .property(ty.0, name)
                .ok_or_else(|| format!("{class} não tem {name}"))?;
            let (field, size) = (Type(p.type_addr), ty.size());
            if p.offset + field.size() > size {
                return Err(format!("{class}.{name} não fica dentro da estrutura"));
            }
            let new = self.make(field, value)?;
            // SAFETY: o campo está dentro da nossa memória, criado junto com a estrutura.
            unsafe { assign(field, held.at().byte_add(p.offset as usize), new.as_ptr()) };
        }
        Ok(held)
    }

    /// Lê um campo de uma estrutura.
    pub fn field(&self, held: &Held, name: &str) -> Result<Held, String> {
        let ty = held.ty();
        let p = self
            .game
            .rtti
            .property(ty.0, name)
            .filter(|p| p.offset + Type(p.type_addr).size() <= ty.size())
            .ok_or_else(|| format!("{} não tem {name}", self.type_name(ty)))?;
        // SAFETY: o campo está dentro de um valor vivo.
        unsafe { Held::copy(Type(p.type_addr), held.as_ptr().byte_add(p.offset as usize)) }
    }

    // ---- funções

    fn read_function(&self, at: u64) -> Option<Function> {
        let m = &ProcessMemory;
        let returns = m
            .ptr(at + 0x18)
            .map(|p| m.ptr(p).map(Type).ok_or(()))
            .transpose()
            .ok()?;
        let params = Array::read(m, at + 0x28, 64)?
            .items(8)
            .map(|slot| {
                let p = m.ptr(slot)?;
                let (ty, flags) = (Type(m.ptr(p)?), m.u64(p + 0x28)?);
                Some(Param {
                    ty,
                    out: flags & OUT != 0,
                    optional: flags & OPTIONAL != 0,
                    game: ty.is("ScriptGameInstance"),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Function {
            at,
            flags: m.u32(at + 0xA8)?,
            returns,
            params,
        })
    }

    /// Funções `name` da classe e das de cima, a mais específica primeiro.
    fn methods(&self, class: u64, name: &str) -> Rc<[Function]> {
        let key = (class, cname(name));
        if let Some(found) = self.functions.borrow().get(&key) {
            return found.clone();
        }
        let m = &ProcessMemory;
        let mut found = Vec::new();
        let mut at = Some(class);
        for _ in 0..MAX_PARENTS {
            let Some(class) = at else { break };
            for list in [0x48, 0x58] {
                let list = Array::read(m, class + list, 16384);
                let slots = list.into_iter().flat_map(|l| l.items(8));
                found.extend(slots.filter_map(|slot| {
                    let f = m.ptr(slot)?;
                    let names = [m.u64(f + 8)?, m.u64(f + 0x10)?];
                    names.contains(&key.1).then(|| self.read_function(f))?
                }));
            }
            at = m.ptr(class + 0x10);
        }
        let found: Rc<[Function]> = found.into();
        if !found.is_empty() {
            self.functions.borrow_mut().insert(key, found.clone());
        }
        found
    }

    /// Chama `name` num objeto. O jogo em andamento e os parâmetros de saída são preenchidos sozinhos.
    pub fn call(&self, object: u64, name: &str, args: &[Arg]) -> Result<Reply, String> {
        let class = self
            .game
            .rtti
            .class_of(object)
            .ok_or("isto não é um objeto do jogo")?;
        self.pick_and_run(class, object, name, args)
    }

    /// Chama uma função estática de uma classe (`GameInstance`, `Vector4`).
    pub fn call_static(&self, class: &str, name: &str, args: &[Arg]) -> Result<Reply, String> {
        self.pick_and_run(self.class(class)?, 0, name, args)
    }

    fn pick_and_run(
        &self,
        class: u64,
        object: u64,
        name: &str,
        args: &[Arg],
    ) -> Result<Reply, String> {
        let found = self.methods(class, name);
        let owner = || self.type_name(Type(class));
        if found.is_empty() {
            return Err(format!("{} não tem a função {name}", owner()));
        }
        let usable = |f: &&Function| (f.flags & STATIC != 0 || object != 0) && f.accepts(args);
        let f = found.iter().find(usable).ok_or_else(|| {
            let forms: Vec<_> = found.iter().map(|f| self.signature(f)).collect();
            format!(
                "{}.{name} não aceita estes valores; as formas são: {}",
                owner(),
                forms.join(" | ")
            )
        })?;
        self.execute(f, object, args)
    }

    /// Chama uma função global pelo nome completo (`GetPlayer;GameInstance`) ou curto, se só houver uma.
    pub fn call_global(&self, name: &str, args: &[Arg]) -> Result<Reply, String> {
        let key = cname(name);
        let known = self.globals.borrow().get(&key).cloned();
        let f = match known {
            Some(f) => f,
            None => {
                let at = self
                    .lookup(GET_FUNCTION, name)
                    .ok_or_else(|| format!("o jogo não tem a função global {name}"))?;
                let f = self
                    .read_function(at)
                    .ok_or_else(|| format!("não consegui ler a função {name}"))?;
                let f = Rc::new(f);
                self.globals.borrow_mut().insert(key, f.clone());
                f
            }
        };
        if !f.accepts(args) {
            return Err(format!("a forma é: {}", self.signature(&f)));
        }
        self.execute(&f, 0, args)
    }

    fn signature(&self, f: &Function) -> String {
        let params: Vec<_> = f
            .params
            .iter()
            .map(|p| {
                let mark = match p {
                    Param { game: true, .. } => "jogo ",
                    Param { out: true, .. } => "saída ",
                    Param { optional: true, .. } => "opcional ",
                    _ => "",
                };
                format!("{mark}{}", self.type_name(p.ty))
            })
            .collect();
        let returns = f
            .returns
            .map_or(String::new(), |t| format!(" -> {}", self.type_name(t)));
        format!("({}){returns}", params.join(", "))
    }

    /// Todas as funções de uma classe que contêm `part` no nome, com a forma de cada uma.
    pub fn functions(&self, class: &str, part: &str) -> Result<Vec<String>, String> {
        Ok(self.functions_from(self.class(class)?, part, MAX_PARENTS))
    }

    /// As funções de todas as classes do jogo, para consulta.
    pub fn all_functions(&self) -> Vec<String> {
        let types = self.game.rtti.all_types().unwrap_or_default();
        let classes = types.iter().filter(|(_, t)| Type(*t).kind() == CLASS);
        classes
            .flat_map(|(_, class)| self.functions_from(*class, "", 1))
            .collect()
    }

    fn functions_from(&self, class: u64, part: &str, parents: usize) -> Vec<String> {
        let m = &ProcessMemory;
        let part = part.to_lowercase();
        let mut out = Vec::new();
        let mut at = Some(class);
        for _ in 0..parents {
            let Some(class) = at else { break };
            for list in [0x48, 0x58] {
                let list = Array::read(m, class + list, 16384);
                for f in list.into_iter().flat_map(|l| l.items(8)) {
                    let name = m
                        .ptr(f)
                        .and_then(|f| self.game.rtti.name(m.u64(f + 0x10)?).zip(Some(f)));
                    if let Some((name, f)) = name
                        && name.to_lowercase().contains(&part)
                        && let Some(f) = self.read_function(f)
                    {
                        let kind = if f.flags & STATIC != 0 {
                            "estática "
                        } else {
                            ""
                        };
                        let owner = self.type_name(Type(class));
                        out.push(format!("{kind}{owner}.{name}{}", self.signature(&f)));
                    }
                }
            }
            at = m.ptr(class + 0x10);
        }
        out
    }

    fn execute(&self, f: &Function, object: u64, args: &[Arg]) -> Result<Reply, String> {
        type F = unsafe extern "system-unwind" fn(*mut c_void, *mut Stack, *mut c_void) -> bool;
        if f.params.len() > MAX_ARGS {
            return Err("função com parâmetros demais".into());
        }
        let instance = self.instance().ok_or("nenhuma partida em andamento")?;
        let mut game = ScriptGame {
            instance,
            valid: 1,
            zero: 0,
        };
        // Donos dos valores até o fim da chamada. Mover um `Held` não move a memória dele.
        let mut held: Vec<Held> = Vec::with_capacity(f.params.len());
        let mut outs = Vec::new();
        let mut changed = Vec::new();
        let mut references: Vec<Box<[u64; 5]>> = Vec::new();
        let mut stack_args = Vec::with_capacity(f.params.len());
        let mut given = args.iter().peekable();
        let native = f.flags & NATIVE != 0;
        for p in &f.params {
            let value = if p.game {
                (&raw mut game).cast()
            } else if p.out {
                let mut new = match filled(&mut given) {
                    // SAFETY: um valor vivo do próprio tipo.
                    Some(h) if h.ty() == p.ty => unsafe { Held::copy(p.ty, h.as_ptr()) }?,
                    _ => Held::new(p.ty)?,
                };
                let at = new.at();
                outs.push(held.len());
                held.push(new);
                at
            } else {
                // Os opcionais que faltam são os últimos.
                let Some(arg) = given.next() else {
                    if native {
                        stack_args.push(ABSENT);
                        continue;
                    }
                    // As de script conferem a quantidade.
                    break;
                };
                let inner = self.referred(p.ty);
                let mut new = self.make(inner.unwrap_or(p.ty), arg)?;
                let at = new.at();
                if inner.is_some() {
                    changed.push(held.len());
                }
                held.push(new);
                match inner {
                    None => at,
                    // O motor lê uma referência de script como {_, _, tipo, valor, _}.
                    Some(ty) => {
                        let value = at.expose_provenance() as u64;
                        let mut r = Box::new([0, 0, ty.0, value, 0]);
                        let at = (&raw mut *r).cast();
                        references.push(r);
                        at
                    }
                }
            };
            stack_args.push(StackValue {
                ty: pointer(p.ty.0),
                value,
            });
        }
        let mut value = f.returns.map(Held::new).transpose()?;
        let mut result = StackValue {
            ty: f.returns.map_or(std::ptr::null(), |t| pointer(t.0)),
            value: value.as_mut().map_or(std::ptr::null_mut(), Held::at),
        };
        // O objeto não pode sumir no meio da própria função.
        let _alive = (object != 0).then(|| self.hold(object)).transpose()?;
        // A tabela do motor, com a nossa escrita de parâmetros.
        let mut table = self
            .layout
            .stack_functions
            .map(|f| (self.base + u64::from(f)) as usize);
        table[5] = write_params as *const () as usize;
        let mut stack = Stack {
            vtable: table.as_ptr().cast(),
            unknown8: 0,
            unknown10: std::ptr::null_mut(),
            context: pointer(object),
            context_again: pointer(object),
            scriptable: pointer(self.scriptable),
            args: stack_args.as_mut_ptr(),
            count: stack_args.len() as u32,
            result: if value.is_some() {
                &raw mut result
            } else {
                std::ptr::null_mut()
            },
            rest: [0; 2],
        };
        let code = if native {
            self.layout.call_native
        } else {
            self.layout.call_script
        };
        let at = (self.base + u64::from(code.rva)) as usize;
        // SAFETY: função conferida byte a byte, na thread do jogo; cada valor tem o tipo que a função declara e vive até
        // depois da chamada.
        let done = unsafe {
            std::mem::transmute::<usize, F>(at)(pointer(f.at), &mut stack, std::ptr::null_mut())
        };
        drop(references);
        if !done {
            return Err("o jogo recusou a chamada".into());
        }
        let mut reply = Reply {
            value,
            outs: Vec::new(),
            references: Vec::new(),
        };
        for (i, h) in held.into_iter().enumerate() {
            if outs.contains(&i) {
                reply.outs.push(h);
            } else if changed.contains(&i) {
                reply.references.push(h);
            }
        }
        Ok(reply)
    }

    /// O tipo dentro de uma referência de script (`script_ref:String`).
    fn referred(&self, ty: Type) -> Option<Type> {
        if ty.kind() != SCRIPT_REF {
            return None;
        }
        let name = self.game.rtti.name(ty.name())?;
        self.ty(name.strip_prefix("script_ref:")?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opcional_ausente_vira_nada_e_a_lista_cabe() {
        let given = StackValue {
            ty: pointer(0x1122),
            value: pointer(0x3344),
        };
        let mut args = [given, ABSENT, ABSENT];
        let stack = |args: &mut [StackValue]| Stack {
            vtable: std::ptr::null(),
            unknown8: 0,
            unknown10: std::ptr::null_mut(),
            context: std::ptr::null_mut(),
            context_again: std::ptr::null_mut(),
            scriptable: std::ptr::null(),
            args: args.as_mut_ptr(),
            count: args.len() as u32,
            result: std::ptr::null_mut(),
            rest: [0; 2],
        };
        let mut to = [0xCC_u8; 256];
        // SAFETY: a pilha vale e o destino tem o tamanho que o motor reserva.
        unsafe { write_params(&stack(&mut args), to.as_mut_ptr()) };
        assert_eq!(to[0], 0x1B);
        assert_eq!(to[1..9], 0x1122_u64.to_le_bytes());
        assert_eq!(to[9..17], 0x3344_u64.to_le_bytes());
        assert_eq!(to[17..21], [0, 0, 0x26, 0xCC]);

        let mut full: Vec<_> = (0..MAX_ARGS)
            .map(|_| StackValue {
                ty: pointer(1),
                value: pointer(2),
            })
            .collect();
        // SAFETY: como acima; 15 × 17 + 1 = 256.
        unsafe { write_params(&stack(&mut full), to.as_mut_ptr()) };
        assert_eq!(to[255], 0x26);
    }
}

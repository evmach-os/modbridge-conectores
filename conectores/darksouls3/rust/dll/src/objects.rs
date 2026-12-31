//! Os objetos únicos do jogo, conferidos pelo nome da classe. O jogo os cria aos poucos, enquanto abre.

use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::{AtomicU64, Ordering::*};
use std::time::Duration;

use mb_loader::classes::Image;
use mb_loader::filelog::FileLog;
use mb_loader::memory::{Memory, ProcessMemory, module_base};
use mb_loader::pattern_scan::{Pattern, resolve_rip_relative};

const EVERY: Duration = Duration::from_secs(1);
/// Quanto do executável copiar de uma vez.
const PIECE: usize = 1 << 20;

/// Os que usamos e a variável de cada um, a partir do começo do executável: quem está no mundo, o progresso da pessoa, o jogo em si, a
/// área, os textos, a mira, os parâmetros e os mapas. Enquanto carrega, o jogo guarda alguns também em lugares passageiros: por isso a variável é
/// a certa desta versão, e a classe só confere.
const CLASSES: [(&str, u64); 8] = [
    ("WorldChrManImp@NS_SPRJ@@", 0x477_FDB8),
    ("GameDataMan@NS_SPRJ@@", 0x475_72B8),
    ("GameMan@NS_SPRJ@@", 0x475_AC00),
    ("FieldArea@NS_SPRJ@@", 0x475_ABD0),
    ("MsgRepositoryImp@NS_SPRJ@@", 0x479_72A0),
    ("LockTgtManImp@NS_SPRJ@@", 0x477_DBE0),
    ("SoloParamRepositoryImp@NS_SPRJ@@", 0x479_8108),
    ("MsbRepositoryImp@NS_SPRJ@@", 0x479_70B8),
];
/// As marcas de evento não têm nome de classe: este é o trecho do jogo que guarda o endereço delas ao fechar uma partida.
const FLAGS_CODE: &str =
    "48 C7 05 ? ? ? ? 00 00 00 00 48 8B 7C 24 38 C7 46 54 FF FF FF FF 48 83 C4 20 5E C3";
/// O começo da função que tira do mundo um personagem criado a pedido.
const REMOVE_CODE: &str = "48 85 D2 0F 84 ? ? ? ? 48 89 5C 24 10 57 48 83 EC 20 48 8B 81 00 30 00 00 48 8B F9 48 8B 89 F8 2F 00 00 48 8B DA";
/// Quem decide para onde anda cada personagem do jogo.
const MOVER: &str = "ComManipulator@NS_SPRJ@@";
/// Quem cria personagens a pedido, e o jogo atualiza a cada quadro.
const CREATOR: &str = "CSDebugChrCreator@NS_SPRJ@@";

pub const WORLD: usize = 0;
pub const GAME_DATA: usize = 1;
pub const GAME: usize = 2;
pub const FIELD: usize = 3;
pub const TEXTS: usize = 4;
pub const PARAMS: usize = 6;
pub const MAPS: usize = 7;
pub const FLAGS: usize = 8;

/// Onde está a variável com o endereço de cada um; 0 = ainda não achada.
static HOLDERS: [AtomicU64; FLAGS + 1] = [const { AtomicU64::new(0) }; FLAGS + 1];
static MOVER_TABLE: AtomicU64 = AtomicU64::new(0);
static CREATOR_TABLE: AtomicU64 = AtomicU64::new(0);
static REMOVER: AtomicU64 = AtomicU64::new(0);
static TABLES: Mutex<Vec<Vec<u32>>> = Mutex::new(Vec::new());

/// Onde o jogo guarda o endereço do objeto, já antes de criá-lo.
pub fn place(which: usize) -> u64 {
    module_base() + CLASSES[which].1
}

/// O endereço do objeto agora, ou `None` se o jogo não o tem.
pub fn get(which: usize) -> Option<u64> {
    let holder = HOLDERS.get(which)?.load(Acquire);
    ProcessMemory.ptr((holder != 0).then_some(holder)?)
}

/// A tabela de funções de quem decide o movimento, ou `None` se ainda não a procuramos.
pub fn mover() -> Option<u64> {
    Some(MOVER_TABLE.load(Acquire)).filter(|t| *t != 0)
}

/// A tabela de funções de quem cria personagens.
pub fn creator() -> Option<u64> {
    Some(CREATOR_TABLE.load(Acquire)).filter(|t| *t != 0)
}

/// A função que tira do mundo quem ele criou.
pub fn remover() -> Option<u64> {
    Some(REMOVER.load(Acquire)).filter(|t| *t != 0)
}

/// O que se acha uma vez só, no próprio executável.
fn once(image: &Image, log: &FileLog) {
    let flags = Pattern::parse(FLAGS_CODE).ok();
    let flags = flags.and_then(|p| p.find_unique(&image.bytes).ok());
    match flags.and_then(|at| resolve_rip_relative(&image.bytes, at, 3, 11)) {
        Some(at) => HOLDERS[FLAGS].store(image.base + at as u64, Release),
        None => log.line("não achei as marcas de evento"),
    }
    match image.tables(MOVER)[..] {
        [table] => MOVER_TABLE.store(image.base + u64::from(table), Release),
        _ => log.line("não achei quem decide o movimento dos personagens"),
    }
    match image.tables(CREATOR)[..] {
        [table] => CREATOR_TABLE.store(image.base + u64::from(table), Release),
        _ => log.line("não achei quem cria personagens"),
    }
    let remove = Pattern::parse(REMOVE_CODE).ok();
    match remove.and_then(|p| p.find_unique(&image.bytes).ok()) {
        Some(at) => REMOVER.store(image.base + at as u64, Release),
        None => log.line("não achei como tirar personagens do mundo"),
    }
}

fn image() -> Option<Image> {
    let base = module_base();
    let header = ProcessMemory.u32(base + 0x3C)?;
    let size = ProcessMemory.u32(base + u64::from(header) + 24 + 56)? as usize;
    let mut bytes = vec![0; size];
    for (i, piece) in bytes.chunks_mut(PIECE).enumerate() {
        // Um pedaço que não dá para ler fica zerado.
        ProcessMemory.read(base + (i * PIECE) as u64, piece);
    }
    Some(Image { base, bytes })
}

/// Procura até achar todos, numa thread própria.
pub fn watch(log: FileLog) -> Result<(), String> {
    let work = move || {
        loop {
            if look(&log) {
                return;
            }
            std::thread::sleep(EVERY);
        }
    };
    std::thread::Builder::new()
        .name("modbridge-objetos".into())
        .spawn(work)
        .map(drop)
        .map_err(|e| e.to_string())
}

/// Verdadeiro = nada mais a procurar.
fn look(log: &FileLog) -> bool {
    let mut tables = TABLES.lock().unwrap_or_else(PoisonError::into_inner);
    if tables.is_empty() {
        let Some(image) = image() else { return false };
        once(&image, log);
        *tables = CLASSES.iter().map(|(c, _)| image.tables(c)).collect();
        for ((class, _), found) in CLASSES.iter().zip(&*tables) {
            if found.is_empty() {
                log.line(format!("o jogo não tem a classe {class}"));
            }
        }
    }
    let mut all = true;
    for (((class, variable), tables), holder) in CLASSES.iter().zip(&*tables).zip(&HOLDERS) {
        if holder.load(Acquire) != 0 || tables.is_empty() {
            continue;
        }
        let at = module_base() + variable;
        if is_one_of(&ProcessMemory, at, module_base(), tables) {
            holder.store(at, Release);
            log.line(format!("{class}: pronto"));
        } else {
            all = false;
        }
    }
    all
}

/// A variável em `at` aponta para um objeto de uma dessas tabelas?
fn is_one_of<M: Memory>(m: &M, at: u64, base: u64, tables: &[u32]) -> bool {
    let first = m.ptr(at).and_then(|object| m.u64(object));
    first.is_some_and(|f| tables.iter().any(|t| base + u64::from(*t) == f))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_loader::fake::{BASE, Fake};

    #[test]
    fn an_object_counts_only_with_its_own_class() {
        let m = Fake::new(0x1000);
        let (variable, object) = (BASE + 0x100, BASE + 0x200);
        let is = |m: &Fake| is_one_of(m, variable, BASE, &[0x800]);
        assert!(!is(&m));
        m.pointer(variable, object);
        m.pointer(object, BASE + 0x900);
        assert!(!is(&m));
        m.pointer(object, BASE + 0x800);
        assert!(is(&m));
    }
}

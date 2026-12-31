//! Uma arma à vista sem item nenhum: só o objeto no mundo.
//!
//! O jogo tem uma fábrica de objetos de item (`gameItemFactorySystem`). As cenas dele a usam para pôr na mão de um personagem algo que ele
//! não carrega. Ela recebe os dados de um item e devolve um objeto com todas as peças, sem mexer no inventário nem nos encaixes: não há
//! o que gravar no save. Os dados são os da arma de verdade, só para ler.

use mb_cyberpunk_call::{Held, Inside};
use mb_cyberpunk_rtti::memory::{Memory, ProcessMemory, module_base};
use mb_vr::math::{Quat, Vec3};

use crate::layout;

/// A fábrica, na tabela virtual do sistema: `(sistema, saída, pedido, dados do item, aparência, nome, ItemID)`.
const CREATE: u64 = 0x1B0;
/// O componente que diz onde a entidade está.
const PLACED: u64 = 0xB0;
/// O número da entidade.
const ID: u64 = 0x48;
/// A lista de entidades vivas, na fábrica.
const ALIVE: u64 = 0x8D18;
/// Um metro, na posição do mundo.
const METER: f32 = 131_072.0;

/// `WorldTransform`.
#[repr(C, align(16))]
#[derive(Debug, Clone, Copy, PartialEq)]
struct At {
    place: [i32; 4],
    turn: [f32; 4],
}

impl At {
    fn new(at: Vec3, turn: Quat) -> Self {
        let fixed = |v: f32| (f64::from(v) * f64::from(METER)).round() as i32;
        Self {
            place: [fixed(at.x), fixed(at.y), fixed(at.z), 0],
            turn: [turn.x, turn.y, turn.z, turn.w],
        }
    }
}

/// O pedido. As quatro funções de aviso ficam vazias: quem pede olha o resultado depois.
#[repr(C, align(16))]
struct Order {
    calls: [u64; 32],
    /// Referência fraca ao dono: endereço e contador. O jogo copia; a nossa é emprestada.
    owner: [u64; 2],
    now: u8,
    rest: [u8; 15],
    at: At,
}

const _: () = {
    assert!(std::mem::offset_of!(Order, owner) == 0x100);
    assert!(std::mem::offset_of!(Order, now) == 0x110);
    assert!(std::mem::offset_of!(Order, at) == 0x120);
    assert!(size_of::<Order>() == 0x140);
};

/// Um objeto pedido. Só na thread do jogo, e tem de ser solto com [`Loose::drop_it`].
#[derive(Debug)]
pub struct Loose {
    token: u64,
    /// O objeto e o componente que diz onde ele está, já conferido.
    placed: Option<(u64, u64)>,
}

impl Loose {
    /// Pede o objeto com estes dados, neste lugar do mundo.
    pub fn ask(
        inside: &Inside,
        owner: u64,
        data: &Held,
        at: Vec3,
        turn: Quat,
    ) -> Result<Self, String> {
        let base = module_base();
        let layout = layout::verify_loose(&ProcessMemory, base)?;
        let system = inside.system("gameItemFactorySystem")?;
        let read = |at: u64| ProcessMemory.u64(at).ok_or("não consegui ler a fábrica");
        let create = read(read(system)? + CREATE)?;
        if create != base + u64::from(layout.create_item.rva) {
            return Err("a fábrica de itens não é a esperada".into());
        }
        // Todo objeto do jogo guarda uma referência a si mesmo.
        let me = [read(owner + 8)?, read(owner + 16)?];
        if me[0] != owner || me[1] == 0 {
            return Err("o dono não tem referência".into());
        }
        if data.object().is_none() || data.bytes().len() != 16 {
            return Err("sem os dados do item".into());
        }
        let order = Order {
            calls: [0; 32],
            owner: me,
            now: 1,
            rest: [0; 15],
            at: At::new(at, turn),
        };
        // Texto vazio: a aparência é a dos dados.
        let look = [0_u64; 4];
        let no_item = [0_u64; 2];
        let mut token = 0_u64;
        type Create = unsafe extern "system" fn(
            u64,
            *mut u64,
            *const Order,
            *const std::ffi::c_void,
            *const u64,
            u64,
            *const u64,
        ) -> *mut u64;
        // SAFETY: a função foi conferida byte a byte e está na tabela do sistema vivo. Ela copia tudo o que recebe.
        unsafe {
            std::mem::transmute::<usize, Create>(create as usize)(
                system,
                &mut token,
                &order,
                data.as_ptr(),
                look.as_ptr(),
                0,
                no_item.as_ptr(),
            );
        }
        (token != 0)
            .then_some(Self {
                token,
                placed: None,
            })
            .ok_or("o jogo não fez o objeto".into())
    }

    /// O objeto, quando já existir: o jogo leva alguns quadros.
    pub fn object(&self) -> Option<u64> {
        let state = ProcessMemory.u32(self.token + 0x20)?;
        matches!(state, 2 | 3)
            .then(|| ProcessMemory.u64(self.token + 0x10))
            .flatten()
            .filter(|o| *o != 0)
    }

    /// O número do objeto no mundo, quando já existir.
    pub fn id(&self) -> Option<u64> {
        ProcessMemory.u64(self.object()? + ID)
    }

    /// Fica aí até a próxima chamada.
    pub fn move_to(&mut self, inside: &Inside, at: Vec3, turn: Quat) -> Result<(), String> {
        let object = self.object().ok_or("ainda sem o objeto")?;
        let base = module_base();
        let layout = layout::verify_loose(&ProcessMemory, base)?;
        let placed = match self.placed {
            Some((of, placed)) if of == object => placed,
            _ => {
                let placed = ProcessMemory.u64(object + PLACED).filter(|p| *p != 0);
                let placed = placed.ok_or("o objeto não tem lugar")?;
                let class = inside.class_name(placed).unwrap_or_default();
                if !class.starts_with("ent") || !class.ends_with("Component") {
                    return Err(format!("isto não é o lugar do objeto: {class}"));
                }
                self.placed = Some((object, placed));
                placed
            }
        };
        type Move = unsafe extern "system" fn(u64, *const At);
        let code = (base + u64::from(layout.place.rva)) as usize;
        // SAFETY: função conferida, com o componente da entidade viva que o pedido segura.
        unsafe { std::mem::transmute::<usize, Move>(code)(placed, &At::new(at, turn)) };
        Ok(())
    }

    /// Tira do mundo e solta.
    pub fn drop_it(self, inside: &Inside) -> Result<(), String> {
        let gone = match self.object() {
            Some(object) => inside.call(object, "Dispose", &[]).map(|_| ()),
            None => Ok(()),
        };
        self.let_go().and(gone)
    }

    /// Só solta o pedido: o mundo do objeto já acabou.
    pub fn let_go(self) -> Result<(), String> {
        let release = ProcessMemory
            .u64(self.token)
            .and_then(|table| ProcessMemory.u64(table + 0x28))
            .ok_or("não consegui soltar o pedido")?;
        type Release = unsafe extern "system" fn(u64);
        // SAFETY: a função de soltar do próprio pedido, com a única referência que é nossa.
        unsafe { std::mem::transmute::<usize, Release>(release as usize)(self.token) };
        Ok(())
    }
}

/// Os números das entidades vivas agora. Só lê, para conferir que nada nosso sobrou.
pub fn alive(inside: &Inside) -> Result<Vec<u64>, String> {
    layout::verify_loose(&ProcessMemory, module_base())?;
    let factory = inside.system("gameItemFactorySystem")?;
    let list = ProcessMemory.u64(factory + ALIVE).filter(|l| *l != 0);
    walk(&ProcessMemory, list.ok_or("sem a lista de entidades")?)
        .ok_or("não consegui ler a lista de entidades".into())
}

/// Uma tabela do jogo: grupos em 0x50, quantos em 0x5C, itens em 0x60 e o tamanho de cada um em 0x6C. Cada item começa com o próximo do
/// grupo, o resumo e o número.
fn walk(memory: &impl Memory, list: u64) -> Option<Vec<u64>> {
    /// Uma lista que mudou no meio da leitura não prende a gente.
    const MOST: usize = 200_000;
    let (groups, items) = (memory.u64(list + 0x50)?, memory.u64(list + 0x60)?);
    let (count, size) = (memory.u32(list + 0x5C)?, memory.u32(list + 0x6C)?);
    let mut out = Vec::new();
    for group in 0..u64::from(count) {
        let mut next = memory.u32(groups + group * 4)?;
        while next != u32::MAX {
            let item = items + u64::from(next) * u64::from(size);
            out.push(memory.u64(item + 8)?);
            next = memory.u32(item)?;
            if out.len() > MOST {
                return None;
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_living_are_read_from_the_table_of_the_game() {
        // Dois grupos: 7 e 9 no primeiro, nenhum no segundo.
        let items: Vec<u64> = vec![1, 7, 0xFFFF_FFFF, 9];
        let groups = [0_u32, u32::MAX];
        let mut list = [0_u64; 14];
        list[10] = groups.as_ptr().expose_provenance() as u64;
        list[11] = 2 << 32;
        list[12] = items.as_ptr().expose_provenance() as u64;
        list[13] = 16 << 32;
        let at = list.as_ptr().expose_provenance() as u64;
        assert_eq!(walk(&ProcessMemory, at), Some(vec![7, 9]));
        assert_eq!(walk(&ProcessMemory, 8), None);
    }

    #[test]
    fn a_place_becomes_the_fixed_numbers_of_the_game() {
        let at = At::new(Vec3::new(1.0, -2.5, 0.0), Quat::new(0.0, 0.0, 0.0, 1.0));
        assert_eq!(at.place, [131_072, -327_680, 0, 0]);
        assert_eq!(at.turn, [0.0, 0.0, 0.0, 1.0]);
        // A cidade passa de 2 km do centro, e o milímetro continua.
        let far = At::new(
            Vec3::new(-2400.001, 0.0, 0.0),
            Quat::new(0.0, 0.0, 0.0, 1.0),
        );
        assert!((far.place[0] as f32 / METER + 2400.001).abs() < 0.001);
    }
}

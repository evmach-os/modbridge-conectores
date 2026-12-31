//! Onde há chão e parede: a pergunta que o próprio jogo faz para pousar os itens (`DropItem.castRay`).

use mb_coop::Ground;
use mb_loader::memory::{Memory, ProcessMemory};
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{Four, Slot, function, some};

/// O jogo cria a resposta e a devolve pelo endereço.
type Cast =
    extern "system-unwind" fn(Object, *const Four, *const Four, *mut Object, Object) -> bool;

/// A escolha que a pergunta exige (`ItemCastRayOption`): o único campo, depois do cabeçalho de 16 bytes, diz para contar também o
/// cenário. A função só lê esse campo, e não guarda o objeto.
#[repr(C, align(16))]
struct Choice {
    header: [u64; 2],
    scenery: u64,
    rest: [u64; 5],
}

static CHOICE: Choice = Choice {
    header: [0; 2],
    scenery: 1,
    rest: [0; 5],
};

pub struct Rays {
    cast: Cast,
    at: Slot,
}

impl Rays {
    pub fn find(types: &Db) -> Result<Self, String> {
        Ok(Self {
            // SAFETY: a assinatura é a que o banco diz: a resposta é um parâmetro de saída.
            cast: unsafe { function(types, "chainsaw.DropItem", "castRay", &[]) }?,
            at: Slot::of(types, "chainsaw.DropItem.ItemCastRayResult", "Position")?,
        })
    }

    pub fn hit(&self, c: Object, from: [f32; 3], to: [f32; 3]) -> Option<[f32; 3]> {
        let four = |[x, y, z]: [f32; 3]| Four([x, y, z, 0.0]);
        let mut said: Object = std::ptr::null_mut();
        let choice = std::ptr::from_ref(&CHOICE).cast_mut().cast();
        let hit = (self.cast)(c, &four(from), &four(to), &mut said, choice);
        let at = self.at.at(some(said).filter(|_| hit)?)?;
        let bytes = ProcessMemory.array::<12>(at)?;
        let part =
            |i: usize| f32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
        let found = [part(0), part(4), part(8)];
        found.iter().all(|v| v.is_finite()).then_some(found)
    }
}

/// O chão deste quadro.
pub struct Here<'a> {
    pub rays: &'a Rays,
    pub context: Object,
}

impl Ground for Here<'_> {
    fn hit(&self, from: [f32; 3], to: [f32; 3]) -> Option<[f32; 3]> {
        self.rays.hit(self.context, from, to)
    }
}

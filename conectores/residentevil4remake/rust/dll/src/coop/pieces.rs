//! Os movimentos que uma peça do cenário empresta a quem a usa: subir uma escada, saltar uma janela, empurrar um portão. O jogo só os põe no
//! corpo de quem está nela (`MotionJackSupplier`), e quem joga aqui pode estar longe: o corpo do amigo os pega da peça que está perto dele.

use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::list::array;
use mb_re_types::object::{Four, Slot, function, some};
use mb_re_types::words::Words;

type GetStatic = extern "system-unwind" fn(Object) -> Object;
type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Part = extern "system-unwind" fn(Object, Object, Object) -> Object;
type GetFour = extern "system-unwind" fn(*mut Four, Object, Object) -> *mut Four;

const SUPPLIER: &str = "chainsaw.MotionJackSupplier";
/// A peça de que ele precisa está a esta distância, contada no chão: o alto de uma escada fica bem acima do lugar dela.
const NEAR_M: f32 = 4.0;
const HIGH_M: f32 = 25.0;
/// Peças por amigo, e movimentos por peça.
const MOST: usize = 6;

pub struct Calls {
    words: Words,
    all: GetStatic,
    moving: Slot,
    body: Get,
    transform: Get,
    place: GetFour,
    part: Part,
    settings: Slot,
    bank: Slot,
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        const OBJECT: &str = "via.GameObject";
        const ALL: &str = "chainsaw.GimmickManager";
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                words: Words::find(types)?,
                all: function(types, ALL, "get_Instance", &[])?,
                moving: Slot::of(types, ALL, "_MoveArray")?,
                body: function(types, "chainsaw.GimmickCore", "get_GameObject", &[])?,
                transform: function(types, OBJECT, "get_Transform", &[])?,
                place: function(types, "via.Transform", "get_Position", &[])?,
                part: function(types, OBJECT, "getComponent", &["System.Type"])?,
                settings: Slot::of(types, SUPPLIER, "_Settings")?,
                bank: Slot::of(types, "chainsaw.MotionJackSupplier.Setting", "MotionBank")?,
            })
        }
    }

    /// Os bancos de movimento das peças perto deste lugar, as mais próximas primeiro. Só valem até o fim da etapa.
    pub fn banks(&self, c: Object, at: [f32; 3]) -> Vec<Object> {
        self.up_to(c, at, NEAR_M, MOST)
    }

    /// Os de todas as peças carregadas, para achar um pelo arquivo.
    pub fn all_banks(&self, c: Object, at: [f32; 3]) -> Vec<Object> {
        self.up_to(c, at, f32::MAX, usize::MAX)
    }

    fn up_to(&self, c: Object, at: [f32; 3], near_m: f32, most: usize) -> Vec<Object> {
        let Some(class) = self.words.class(c, SUPPLIER) else {
            return Vec::new();
        };
        let all = some((self.all)(c)).and_then(|g| self.moving.get(g));
        let one = |core: Object| {
            let body = some((self.body)(c, some(core)?))?;
            let mut place = Four([0.0; 4]);
            (self.place)(&mut place, c, some((self.transform)(c, body))?);
            let [x, y, z, _] = place.0;
            let far = reach([x, y, z], at, near_m)?;
            Some((far, some((self.part)(c, body, class))?))
        };
        let mut near: Vec<_> = all
            .map(array)
            .unwrap_or_default()
            .into_iter()
            .filter_map(one)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut banks = Vec::new();
        for (_, supplier) in near.into_iter().take(most) {
            let settings = self.settings.get(supplier).map(array).unwrap_or_default();
            for setting in settings.into_iter().filter_map(some) {
                if let Some(bank) = self.bank.get(setting).filter(|b| !banks.contains(b)) {
                    banks.push(bank);
                }
            }
        }
        banks
    }
}

/// A que distância no chão uma peça está de alguém. `None` = longe demais para ele a usar.
fn reach(piece: [f32; 3], who: [f32; 3], near_m: f32) -> Option<f32> {
    let far = (piece[0] - who[0]).hypot(piece[2] - who[2]);
    let near = near_m > NEAR_M || (piece[1] - who[1]).abs() <= HIGH_M;
    (far <= near_m && near).then_some(far)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_is_high_on_a_ladder_still_uses_it() {
        let ladder = [10.0, 0.0, 0.0];
        assert_eq!(reach(ladder, [10.0, 8.0, 1.0], NEAR_M), Some(1.0));
        assert_eq!(reach(ladder, [15.0, 0.0, 0.0], NEAR_M), None, "longe");
        assert_eq!(
            reach(ladder, [10.0, 40.0, 0.0], NEAR_M),
            None,
            "outro lugar do mapa"
        );
    }
}

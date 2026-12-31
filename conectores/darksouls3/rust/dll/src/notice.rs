//! O aviso de botão na fogueira que um amigo acendeu com o mapa aberto aqui. O roteiro dela já esperava alguém acendê-la e não confere de
//! novo: o toque já abre o descanso, mas o aviso continuaria "Acender a fogueira". Os dois avisos são linhas iguais de uma tabela do jogo,
//! que só diferem no texto; perto de uma dessas fogueiras, o de acender mostra o texto do de descansar.
//!
//! Vale só na memória: o save não guarda a tabela. Quando o mapa carrega de novo, o roteiro recomeça certo sozinho.

use std::sync::{Mutex, PoisonError};

use mb_loader::memory::{Memory, ProcessMemory};

use crate::world::distance;
use crate::{doors, objects, params};

/// O aviso de acender e o de descansar, e neles o texto.
const LIGHT: u32 = 6100;
const REST: u32 = 6101;
const TEXT: u64 = 0x30;
/// Mais longe do que isto, o aviso é de outra coisa.
const NEAR_M: f32 = 6.0;

#[derive(Default)]
struct Fires {
    /// Acesas por um amigo, ainda sem lugar.
    new: Vec<u32>,
    places: Vec<[f32; 3]>,
    /// O texto trocado: onde, e o que estava lá.
    changed: Option<(u64, u32)>,
}

static FIRES: Mutex<Option<Fires>> = Mutex::new(None);

/// Um amigo acendeu esta fogueira, pela entidade.
pub fn lit(entity: u32) {
    let mut fires = FIRES.lock().unwrap_or_else(PoisonError::into_inner);
    fires.get_or_insert_default().new.push(entity);
}

/// Deve estar trocado?
fn swapped(places: &[[f32; 3]], me: Option<[f32; 3]>) -> bool {
    me.is_some_and(|me| places.iter().any(|p| distance(*p, me) <= NEAR_M))
}

/// O texto do aviso de acender, e o que ele deve passar a ser.
fn texts() -> Option<(u64, u32, u32)> {
    let m = &ProcessMemory;
    let tables = objects::get(objects::PARAMS)?;
    let at = |id| Some(params::line(m, tables, params::BUTTONS, id)? + TEXT);
    let light = at(LIGHT)?;
    Some((light, m.u32(light)?, m.u32(at(REST)?)?))
}

/// A cada leitura, fora do quadro do jogo. `me` = onde a pessoa está; `None` = carregando ou no menu.
pub fn tick(me: Option<[f32; 3]>) {
    let mut fires = FIRES.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(all) = fires.as_mut() else {
        return;
    };
    if let Some(maps) = objects::get(objects::MAPS) {
        let new = std::mem::take(&mut all.new).into_iter();
        let places = new.filter_map(|entity| doors::place_of(&ProcessMemory, maps, entity));
        all.places.extend(places);
    }
    match (swapped(&all.places, me), all.changed) {
        (true, None) => {
            if let Some((at, light, rest)) = texts()
                && ProcessMemory.write(at, &rest.to_le_bytes())
            {
                all.changed = Some((at, light));
            }
        }
        (false, Some((at, light))) => {
            ProcessMemory.write(at, &light.to_le_bytes());
            all.changed = None;
        }
        _ => {}
    }
    if me.is_none() {
        *fires = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_by_a_fire_a_friend_lit() {
        let fires = [[10.0, 0.0, 0.0], [90.0, 0.0, 0.0]];
        assert!(swapped(&fires, Some([12.0, 0.0, 3.0])));
        assert!(
            !swapped(&fires, Some([50.0, 0.0, 0.0])),
            "outra, ainda apagada"
        );
        assert!(!swapped(&fires, None), "carregando");
        assert!(!swapped(&[], Some([0.0; 3])));
    }
}

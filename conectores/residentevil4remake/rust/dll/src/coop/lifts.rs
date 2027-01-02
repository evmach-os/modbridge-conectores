//! O que vai e volta no cenário: o elevador e a tampa da fornalha. Não é progresso, e por isso não são marcas: o último que mexe vale para
//! todos ([`mb_coop::Engine::switches`]). Quem está dentro sobe junto com o amigo que apertou o botão; quem ficou fora o chama de volta.

use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::list::array;
use mb_re_types::object::{Kinds, Slot, function};

type Number = extern "system-unwind" fn(Object, Object) -> i32;
type Ask = extern "system-unwind" fn(Object, Object, i32, bool);
type SetFlag = extern "system-unwind" fn(Object, Object, bool, Object, Object);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lift {
    Elevator,
    /// A tampa da fornalha: a alavanca liga a marca dela, ela se abre por um tempo e se fecha sozinha.
    Cover,
    /// O do mercador: leva só quem quer atirar ao alvo.
    Own,
}

/// Os lados são dois: o elevador de mais andares fica o de cada um.
const FLOORS: usize = 2;

pub struct Calls {
    kinds: Kinds<Lift>,
    floors: Slot,
    at: Number,
    asked: Number,
    ask: Ask,
    step: Number,
    /// Abrindo-se e aberta.
    open: [i32; 2],
    set_flag: SetFlag,
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        const ELEVATOR: &str = "chainsaw.GmElevator";
        const COVER: &str = "chainsaw.GmBlastFurnaceCover";
        // A filha vem antes: vale a primeira que servir.
        let kinds = [
            ("chainsaw.GmElevatorShootingGallery", Lift::Own),
            (ELEVATOR, Lift::Elevator),
            (COVER, Lift::Cover),
        ];
        let steps = types.constants(&format!("{COVER}.RoutineType"));
        let step = |name: &str| {
            let found = steps.iter().find(|(n, _)| n == name);
            (found.map(|(_, v)| *v as i32)).ok_or(format!("não achei o passo {name} da tampa"))
        };
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                kinds: Kinds::of(types, kinds.map(|(n, kind)| (n.to_string(), kind)))?,
                floors: Slot::of(types, ELEVATOR, "_Floors")?,
                at: function(types, ELEVATOR, "get_CurFloor", &[])?,
                asked: function(types, ELEVATOR, "get_ReqFloor", &[])?,
                ask: function(types, ELEVATOR, "requestFloor", &[])?,
                step: function(types, COVER, "get_Routine", &[])?,
                open: [step("OPEN")?, step("OPENED")?],
                set_flag: function(types, "chainsaw.GmBase", "setGmFlag", &[])?,
            })
        }
    }

    pub fn is_one(&self, part: Object) -> bool {
        matches!(self.kinds.find(part), Some(Lift::Elevator | Lift::Cover))
    }

    /// De que lado está. `None`: ainda não se sabe, ou não é dos que se dividem.
    pub fn side(&self, c: Object, part: Object) -> Option<bool> {
        match self.kinds.find(part)? {
            Lift::Elevator => {
                let floors = array(self.floors.get(part)?).len();
                heading((self.at)(c, part), (self.asked)(c, part), floors)
            }
            Lift::Cover => Some(self.open.contains(&(self.step)(c, part))),
            Lift::Own => None,
        }
    }

    /// Leva-o a este lado, como se alguém daqui o tivesse pedido.
    pub fn turn(&self, c: Object, part: Object, on: bool) {
        match self.kinds.find(part) {
            // Chamado de fora: o jogo não espera ninguém entrar.
            Some(Lift::Elevator) => (self.ask)(c, part, i32::from(on), true),
            // Fechar-se é com ela.
            Some(Lift::Cover) if on => {
                let nothing = std::ptr::null_mut();
                (self.set_flag)(c, part, true, nothing, nothing);
            }
            _ => {}
        }
    }
}

/// Para onde o elevador vai: o andar pedido vale mais que o de agora.
fn heading(at: i32, asked: i32, floors: usize) -> Option<bool> {
    let to = if asked >= 0 { asked } else { at };
    (floors == FLOORS && (0..FLOORS as i32).contains(&to)).then_some(to == 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lift_counts_as_where_it_is_going() {
        assert_eq!(heading(0, -1, 2), Some(false));
        assert_eq!(heading(0, 1, 2), Some(true), "pedido, e ainda parado");
        assert_eq!(heading(1, -1, 2), Some(true));
    }

    #[test]
    fn a_lift_with_more_floors_or_still_unknown_is_left_alone() {
        assert_eq!(heading(2, -1, 3), None);
        assert_eq!(heading(-1, -1, 2), None);
    }
}

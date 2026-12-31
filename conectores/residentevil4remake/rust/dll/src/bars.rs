//! As faixas pretas que o jogo põe em cima e embaixo das cenas quando a imagem não é larga. Em volta da cabeça elas tapariam metade
//! do mundo: somem só em VR.

use mb_loader::memory::{Memory, ProcessMemory};
use mb_re_types::db::{Db, Type};
use mb_re_types::engine::Object;

type GetStatic = extern "system-unwind" fn(Object) -> Object;
type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Is = extern "system-unwind" fn(Object, Object) -> bool;
type Set = extern "system-unwind" fn(Object, Object, bool);

const SCENES: &str = "chainsaw.TimelineEventManager";
const BARS: &str = "chainsaw.EventBlackBoardSetupController";

pub struct Bars {
    scenes: GetStatic,
    bars: Get,
    drawn: Is,
    set_drawn: Set,
    /// Onde o controle das faixas guarda o objeto delas: a classe, para achar o começo dos campos, e o lugar entre eles.
    object: (Type, u32),
}

impl Bars {
    pub fn find(types: &Db) -> Result<Self, String> {
        let at = |of, name| types.address(of, name, &[]).map(|a| a as usize);
        let of = types
            .find(BARS)
            .ok_or_else(|| format!("não achei {BARS}"))?;
        let field = types
            .fields(of)
            .into_iter()
            .find(|f| f.name == "_GuiObject");
        let field = field.ok_or("não achei o objeto das faixas")?;
        let all = [
            at(SCENES, "get_Instance")?,
            at(SCENES, "get_BlackBoardController")?,
            at("via.GameObject", "get_DrawSelf")?,
            at("via.GameObject", "set_DrawSelf")?,
        ];
        // SAFETY: o banco diz que ali estão estas funções; as assinaturas são as do motor para elas.
        unsafe {
            Ok(Self {
                scenes: std::mem::transmute::<usize, GetStatic>(all[0]),
                bars: std::mem::transmute::<usize, Get>(all[1]),
                drawn: std::mem::transmute::<usize, Is>(all[2]),
                set_drawn: std::mem::transmute::<usize, Set>(all[3]),
                object: (of, field.offset),
            })
        }
    }

    /// Mostra ou esconde. Só dentro de uma etapa do motor, com o ambiente da thread.
    pub fn show(&self, types: &Db, context: Object, on: bool) -> Option<()> {
        let some = |o: Object| (!o.is_null()).then_some(o);
        let scenes = some((self.scenes)(context))?;
        let bars = some((self.bars)(context, scenes))?;
        let (of, offset) = self.object;
        let at = bars.addr() as u64 + types.fields_at(of)? + u64::from(offset);
        let object = std::ptr::with_exposed_provenance_mut(ProcessMemory.ptr(at)? as usize);
        if (self.drawn)(context, object) != on {
            (self.set_drawn)(context, object, on);
        }
        Some(())
    }
}

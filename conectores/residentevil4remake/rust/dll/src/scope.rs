//! A luneta da arma na mão. O próprio jogo mostra a imagem ampliada dentro do vidro dela, com a cruz: é só levá-la ao olho. Aqui se
//! desfaz o que ele muda para a mira de tela inteira, que em VR não há, e o analógico troca o zoom.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use mb_re_types::db::Db;
use mb_re_types::engine::Object;

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Is = extern "system-unwind" fn(Object, Object) -> bool;
type SetIs = extern "system-unwind" fn(Object, Object, bool);
type Ask = extern "system-unwind" fn(Object, Object);
type IsPart = extern "system-unwind" fn(Object, Object, u64) -> bool;
type SetPart = extern "system-unwind" fn(Object, Object, u64, bool);

/// A peça do modelo com o corpo da arma, que o jogo apaga com a luneta no olho.
const BODY: u64 = 0;

/// Há uma luneta na mão?
static ON: AtomicBool = AtomicBool::new(false);
/// Trocar o quanto ela amplia.
static NEXT: AtomicBool = AtomicBool::new(false);
static PUSHED: AtomicBool = AtomicBool::new(false);

/// O analógico para cima ou para baixo, a cada leitura: um empurrão troca o zoom uma vez.
pub fn stick(up: i16) {
    if pushed(up, &PUSHED) && ON.load(Relaxed) {
        NEXT.store(true, Relaxed);
    }
}

/// Só no começo do empurrão. Para soltar, ele volta mais do que para apertar: não treme no limite.
fn pushed(up: i16, was: &AtomicBool) -> bool {
    let before = was.load(Relaxed);
    let now = up.unsigned_abs() > if before { 12_000 } else { 22_000 };
    was.store(now, Relaxed);
    now && !before
}

pub struct Scoped {
    has: Is,
    control: Get,
    /// O jogo esconde o corpo da arma com a luneta no olho, porque a imagem dela tomaria a tela inteira.
    show: SetIs,
    next: Ask,
    mesh: Get,
    is_on: IsPart,
    set_on: SetPart,
}

impl Scoped {
    pub fn find(types: &Db) -> Result<Self, String> {
        macro_rules! function {
            ($of:literal, $name:literal, $params:expr, $kind:ty) => {{
                let at = types.address($of, $name, $params)? as usize;
                // SAFETY: o banco diz que ali está esta função; a assinatura é a do motor para ela.
                unsafe { std::mem::transmute::<usize, $kind>(at) }
            }};
        }
        const GUN: &str = "chainsaw.Gun";
        Ok(Self {
            has: function!("chainsaw.Gun", "get_HasScope", &[], Is),
            control: function!("chainsaw.Gun", "get_ScopeController", &[], Get),
            show: {
                let at = types.address(GUN, "setScopeWeaponDisp", &["System.Boolean"])?;
                // SAFETY: a mesma de cima.
                unsafe { std::mem::transmute::<usize, SetIs>(at as usize) }
            },
            next: function!("chainsaw.ScopeController", "switchZoomRate", &[], Ask),
            mesh: function!("chainsaw.Arms", "get_Mesh", &[], Get),
            is_on: function!(
                "via.render.Mesh",
                "getPartsEnable",
                &["System.UInt64"],
                IsPart
            ),
            set_on: function!(
                "via.render.Mesh",
                "setPartsEnable",
                &["System.UInt64", "System.Boolean"],
                SetPart
            ),
        })
    }

    /// Uma vez por quadro, com a arma de fogo na mão (`chainsaw.Gun`). Ela tem luneta?
    pub fn step(&self, context: Object, gun: Object) -> bool {
        let has = (self.has)(context, gun);
        #[cfg(debug_assertions)]
        if ON.load(Relaxed) != has {
            let part = !(self.control)(context, gun).is_null();
            crate::carry::note(format!("luneta: {has}, com a peça dela: {part}"));
        }
        ON.store(has, Relaxed);
        let asked = NEXT.swap(false, Relaxed);
        if !has {
            return false;
        }
        (self.show)(context, gun, true);
        let mesh = (self.mesh)(context, gun);
        if !mesh.is_null() && !(self.is_on)(context, mesh, BODY) {
            (self.set_on)(context, mesh, BODY, true);
        }
        let control = (self.control)(context, gun);
        if asked && !control.is_null() {
            (self.next)(context, control);
        }
        true
    }

    pub fn stop(&self) {
        ON.store(false, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_push_changes_the_zoom_once() {
        let was = AtomicBool::new(false);
        let path = [
            0, 15_000, 23_000, 32_000, 15_000, 23_000, 5_000, -30_000, -32_000,
        ];
        let times = path.into_iter().filter(|up| pushed(*up, &was)).count();
        assert_eq!(times, 2);
    }
}

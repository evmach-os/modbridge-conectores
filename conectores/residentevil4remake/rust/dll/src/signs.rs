//! Os avisos que o jogo desenha por cima da imagem. Ele os põe no mesmo ponto dos dois olhos, com a câmera dele: em VR ficariam no
//! infinito e fora do objeto. Aqui os de um objeto ("pegar", "abrir") vão para cima dele em cada olho, e os outros, para uma distância
//! boa de ler. Os que o jogo já desenha no mundo ficam como estão.

use std::sync::atomic::{AtomicBool, Ordering::*};

use mb_loader::memory::{Memory, ProcessMemory};
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{Slot, some};
use mb_vr::lens::{mark, no_nearer};
use mb_vr::math::{Pose, Vec3};

use crate::hud::Hud;
use crate::player::part;

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Number = extern "system-unwind" fn(Object, Object) -> i32;
/// O motor recebe um vetor pelo endereço dele, alinhado.
type SetPlace = extern "system-unwind" fn(Object, Object, *const Room);

#[repr(C, align(16))]
struct Room([f32; 4]);

/// `chainsaw.GuiType`: os avisos de ação e os de item.
const ACTIONS: [i32; 2] = [44, 45];
const ITEMS: i32 = 63;
/// Os textos e desenhos presos na tela que aparecem com a pessoa andando: botões, registro, dicas, legendas, relógios, veículos, quem
/// a acompanha e o tiro ao alvo.
const FLAT: [i32; 33] = [
    20, 21, 26, 43, 50, 51, 52, 62, 64, 74, 76, 81, 85, 88, 89, 90, 91, 92, 94, 95, 96, 100, 101,
    102, 104, 118, 119, 120, 121, 122, 136, 143, 145,
];
/// A tela em que o jogo faz as contas dos avisos.
const SCREEN: [f32; 2] = [1920.0, 1080.0];
/// `via.gui.ViewType.Screen`.
const ON_SCREEN: i32 = 0;
/// A que distância ler o que não é de nenhum objeto, em metros.
const READING: f32 = 2.0;
/// Mais perto que isto os olhos cruzam demais para ler.
const NEAREST: f32 = 0.5;
/// Fora da vista.
const AWAY: f32 = -1.0e4;

/// Um olho, no mundo do jogo.
#[derive(Debug, Clone, Copy)]
pub struct Seen {
    pub eye: Pose,
    /// O meio dos olhos.
    pub middle: Pose,
    /// Metade da abertura da imagem, para o lado e para cima, em radianos.
    pub half: [f32; 2],
}

pub struct Signs {
    transform: Get,
    view: Get,
    kind: Number,
    place: SetPlace,
    screen: u64,
    action: u64,
    item: u64,
    panel: Slot,
    open: Slot,
    at: Slot,
    owner: Slot,
    of: Slot,
    moved: AtomicBool,
}

impl Signs {
    pub fn find(types: &Db) -> Result<Self, String> {
        const ACTION: &str = "chainsaw.FloatIconGuiBehavior";
        const OPEN: &str = "chainsaw.FloatIconGuiBehavior.OpenParam";
        const ITEM: &str = "chainsaw.ItemIconGuiBehavior";
        const BASE: &str = "chainsaw.GuiBehaviorBase";
        let at =
            |of, name, params: &[&str]| Ok::<_, String>(types.address(of, name, params)? as usize);
        let record = |of: &str| {
            let found = types.find(of).ok_or_else(|| format!("não achei {of}"))?;
            Ok::<_, String>(types.record(found))
        };
        // SAFETY: o banco diz que ali estão estas funções; as assinaturas são as do motor para elas.
        let (transform, view, kind, place) = unsafe {
            (
                std::mem::transmute::<usize, Get>(at("via.GameObject", "get_Transform", &[])?),
                std::mem::transmute::<usize, Get>(at("via.gui.GUI", "get_View", &[])?),
                std::mem::transmute::<usize, Number>(at("via.gui.View", "get_ViewType", &[])?),
                std::mem::transmute::<usize, SetPlace>(at(
                    "via.gui.TransformObject",
                    "set_Position",
                    &["via.vec3"],
                )?),
            )
        };
        Ok(Self {
            transform,
            view,
            kind,
            place,
            screen: record("via.gui.GUI")?,
            action: record(ACTION)?,
            item: record(ITEM)?,
            panel: Slot::of(types, BASE, "<_ControlPanel>k__BackingField")?,
            open: Slot::of(types, ACTION, "_OpenParam")?,
            at: Slot::of(types, OPEN, "WorldPos")?,
            owner: Slot::of(types, OPEN, "Owner")?,
            of: Slot::of(types, ITEM, "<OwnerObject>k__BackingField")?,
            moved: AtomicBool::new(false),
        })
    }

    /// Antes de cada olho, dentro de uma etapa do motor. `None` = a imagem não é a da primeira pessoa: tudo volta ao lugar.
    pub fn step(&self, hud: &Hud, types: &Db, context: Object, seen: Option<&Seen>) {
        if seen.is_none() && !self.moved.swap(false, Relaxed) {
            return;
        }
        let aside = seen.and_then(|s| {
            let ahead = s.middle.transform_point(Vec3::new(0.0, 0.0, -READING));
            Some(mark(s.eye, s.half, ahead)?[0] * SCREEN[0] / 2.0)
        });
        for kind in FLAT {
            if seen.is_some() && !hud.open(context, kind) {
                continue;
            }
            for object in hud.of_kind(types, context, kind) {
                self.shift(context, object, aside.unwrap_or(0.0));
            }
        }
        let Some(seen) = seen else { return };
        self.moved.store(true, Relaxed);
        let mut known = Vec::new();
        for kind in ACTIONS.into_iter().filter(|k| hud.open(context, *k)) {
            for object in hud.of_kind(types, context, kind) {
                known.extend(self.over(context, object, seen));
            }
        }
        if known.is_empty() || !hud.open(context, ITEMS) {
            return;
        }
        // O nome do item é outra tela, no mesmo ponto do botão.
        for object in hud.of_kind(types, context, ITEMS) {
            let sign = self.part(context, object, self.item);
            let Some(sign) = sign else { continue };
            let owner = self.of.get(sign);
            let same = known.iter().find(|(of, _)| owner == Some(*of));
            if let (Some((_, at)), Some(panel)) = (same, self.panel.get(sign)) {
                self.put(context, panel, *at);
            }
        }
    }

    fn part(&self, context: Object, object: Object, record: u64) -> Option<Object> {
        part(some((self.transform)(context, object))?, record)
    }

    fn put(&self, context: Object, what: Object, [x, y]: [f32; 2]) {
        (self.place)(context, what, &Room([x, y, 0.0, 0.0]));
    }

    /// A tela inteira vai um pouco para o lado, ao contrário em cada olho.
    fn shift(&self, context: Object, object: Object, aside: f32) -> Option<()> {
        let screen = self.part(context, object, self.screen)?;
        let view = some((self.view)(context, screen))?;
        if (self.kind)(context, view) == ON_SCREEN {
            self.put(context, view, [aside, 0.0]);
        }
        Some(())
    }

    /// Põe o aviso em cima do objeto. Devolve de quem ele é, e onde ficou.
    fn over(&self, context: Object, object: Object, seen: &Seen) -> Option<(Object, [f32; 2])> {
        let sign = self.part(context, object, self.action)?;
        let open = self.open.get(sign)?;
        let from = self.at.at(open)?;
        let real = |i: u64| Some(f32::from_bits(ProcessMemory.u32(from + i * 4)?));
        let point = Vec3::new(real(0)?, real(1)?, real(2)?);
        // Um aviso fechado fica sem lugar.
        if point == Vec3::new(0.0, 0.0, 0.0) || !point.is_finite() {
            return None;
        }
        let point = no_nearer(seen.middle.position, point, NEAREST);
        let at = on_screen(mark(seen.eye, seen.half, point), seen.half);
        self.put(context, self.panel.get(sign)?, at);
        Some((self.owner.get(open)?, at))
    }
}

/// Da imagem (-1 a 1, para cima) para a tela do jogo (para baixo). Ele a encolhe por igual até caber na largura.
fn on_screen(mark: Option<[f32; 2]>, [side, up]: [f32; 2]) -> [f32; 2] {
    let Some([x, y]) = mark else {
        return [AWAY; 2];
    };
    let [wide, high] = SCREEN.map(|s| s / 2.0);
    [wide + x * wide, high - y * wide * up.tan() / side.tan()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_goes_where_the_game_would_draw_it() {
        let half = [50f32.to_radians(), 52f32.to_radians()];
        assert_eq!(on_screen(Some([0.0, 0.0]), half), [960.0, 540.0]);
        // A borda de cima da imagem fica além da tela de 1080 do jogo, porque a do headset é mais alta.
        let [x, y] = on_screen(Some([1.0, 1.0]), half);
        assert_eq!(x, 1920.0);
        assert!((y - (540.0 - 960.0 * half[1].tan() / half[0].tan())).abs() < 0.01 && y < 0.0);
        assert_eq!(on_screen(None, half), [AWAY; 2]);
    }
}
